use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read as _;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::super::MC_VERSION;

const MAX_PROBE_OUTPUT: u64 = 64 * 1024;
const XDG: [(&str, &str); 3] = [
    ("XDG_CONFIG_HOME", "config"),
    ("XDG_DATA_HOME", "data"),
    ("XDG_CACHE_HOME", "cache"),
];

pub(super) struct Profile {
    pub version: String,
    pub home: PathBuf,
    pub config: PathBuf,
    pub data: Option<PathBuf>,
    pub system: Vec<PathBuf>,
}

impl Profile {
    pub fn discover(
        mc: &OsStr,
        config: Option<PathBuf>,
        data: Option<PathBuf>,
        installing: bool,
    ) -> Result<Self, String> {
        let home = absolute_env("HOME")
            .or_else(dirs::home_dir)
            .filter(|path| path.is_absolute())
            .ok_or("could not determine the Midnight Commander home directory")?;
        if !installing && let Some(config) = &config {
            return Ok(Self {
                version: "explicit recovery profile".into(),
                home,
                config: config.clone(),
                data,
                system: Vec::new(),
            });
        }
        let profile_override = std::env::var_os("MC_PROFILE_ROOT")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        if profile_override
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err("MC_PROFILE_ROOT must be an absolute path".into());
        }
        let scratch = tempfile::Builder::new()
            .prefix("arcforge-mc-probe-")
            .tempdir()
            .map_err(|error| error.to_string())?;
        let scratch_path = fs::canonicalize(scratch.path()).map_err(|error| error.to_string())?;
        let probe_home = scratch_path.join("home");
        fs::create_dir(&probe_home).map_err(|error| error.to_string())?;
        let mut mappings = vec![(probe_home.clone(), home.clone())];
        let mut overrides = vec![("HOME", probe_home)];
        if let Some(target) = profile_override
            && target.as_os_str() != home.as_os_str()
        {
            let probe = scratch_path.join("profile");
            fs::create_dir(&probe).map_err(|error| error.to_string())?;
            mappings.push((probe.clone(), target));
            overrides.push(("MC_PROFILE_ROOT", probe));
        } else {
            for (variable, name) in XDG {
                if let Some(actual) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
                    let actual = PathBuf::from(actual);
                    if !actual.is_absolute() {
                        return Err(format!(
                            "{variable} must be absolute; set it to the full path used by Midnight Commander"
                        ));
                    }
                    let probe = scratch_path.join(name);
                    mappings.push((probe.clone(), actual));
                    overrides.push((variable, probe));
                }
            }
        }
        let command = || {
            let mut command = Command::new(mc);
            command
                .env("LC_ALL", "C")
                .env("TERM", "xterm-256color")
                .env_remove("MC_PROFILE_ROOT");
            for (variable, _) in XDG {
                command.env_remove(variable);
            }
            command.envs(overrides.iter().map(|(key, value)| (*key, value)));
            command
        };
        let version = read_probe(command(), "--version")?;
        let version = version
            .split(|&byte| byte == b'\n')
            .next()
            .unwrap_or_default();
        if installing && version != MC_VERSION.as_bytes() {
            return Err(format!(
                "supported menu host is Midnight Commander 4.8.33; found {}",
                super::escape(&String::from_utf8_lossy(version))
            ));
        }
        let reported = parse_paths(&read_probe(command(), "-F")?)?;
        let remap = |path: PathBuf| {
            mappings
                .iter()
                .find_map(|(temporary, actual)| {
                    path.strip_prefix(temporary)
                        .ok()
                        .map(|suffix| actual.join(suffix))
                })
                .ok_or("MC reported an unexpected user directory; supply explicit profile paths")
        };
        Ok(Self {
            version: String::from_utf8_lossy(version).into_owned(),
            home,
            config: match config {
                Some(path) => path,
                None => remap(reported.user_config)?,
            },
            data: Some(match data {
                Some(path) => path,
                None => remap(reported.user_data)?,
            }),
            system: vec![reported.system_config, reported.system_data],
        })
    }
}

fn absolute_env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn read_probe(mut command: Command, option: &str) -> Result<Vec<u8>, String> {
    let mut child = command
        .arg(option)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            format!("could not run Midnight Commander {option}: {error}. Check --mc and PATH")
        })?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped output")
        .take(MAX_PROBE_OUTPUT + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > MAX_PROBE_OUTPUT {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    read.map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_PROBE_OUTPUT {
        return Err("Midnight Commander reported too much profile data".into());
    }
    if !status.success() {
        return Err(format!(
            "Midnight Commander {option} failed ({status}); check the executable and profile options"
        ));
    }
    Ok(bytes)
}

struct ReportedPaths {
    user_config: PathBuf,
    user_data: PathBuf,
    system_config: PathBuf,
    system_data: PathBuf,
}

fn parse_paths(bytes: &[u8]) -> Result<ReportedPaths, String> {
    let mut section = None;
    let mut slots: [Option<PathBuf>; 4] = Default::default();
    for line in bytes.split(|&byte| byte == b'\n') {
        let line = line.trim_ascii_start();
        if line.starts_with(b"[") {
            section = match line {
                b"[System data]" => Some(0),
                b"[User data]" => Some(2),
                _ => None,
            };
        }
        let Some(section) = section else { continue };
        let (offset, value) = if let Some(value) = line.strip_prefix(b"Config directory:") {
            (0, value)
        } else if let Some(value) = line.strip_prefix(b"Data directory:") {
            (1, value)
        } else {
            continue;
        };
        let value = value.trim_ascii_start();
        let path = PathBuf::from(OsString::from_vec(value.to_vec()));
        if !path.is_absolute()
            || value.contains(&0)
            || slots[section + offset].replace(path).is_some()
        {
            return Err("invalid or duplicate directory in Midnight Commander path report".into());
        }
    }
    let [
        Some(system_config),
        Some(system_data),
        Some(user_config),
        Some(user_data),
    ] = slots
    else {
        return Err("Midnight Commander did not report all config and data directories".into());
    };
    Ok(ReportedPaths {
        user_config,
        user_data,
        system_config,
        system_data,
    })
}
