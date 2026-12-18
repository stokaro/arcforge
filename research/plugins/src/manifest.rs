//! What the host keeps about an installed provider or module, checked before
//! anything of it runs. A provider brings its manifest. A WCX module cannot
//! describe itself, so ArcForge writes its record when the user adds it.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::message::{Backend, Format, Hello, Identity, Operation, PROTOCOL, Versions};
use crate::pe::{self, Machine};
use crate::{from_hex, to_hex};

/// A member this version does not know is an error: a misspelled restriction
/// must not be ignored.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderManifest {
    pub schema: String,
    pub version: u32,
    pub id: String,
    pub provider_version: String,
    pub name: String,
    pub license: String,
    pub protocol: Versions,
    pub formats: Vec<ManifestFormat>,
    pub programs: Vec<Program>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFormat {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    #[serde(default)]
    pub signatures: Vec<Signature>,
    pub operations: Vec<Operation>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    pub offset: u32,
    pub hex: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// As `std::env::consts` names them.
    pub os: String,
    pub arch: String,
    /// Relative to the manifest's folder.
    pub path: String,
    pub sha256: String,
}

pub const PROVIDER_SCHEMA: &str = "arcforge.provider-manifest";

/// The record of one WCX module, written by ArcForge.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleRecord {
    pub schema: String,
    pub version: u32,
    pub id: String,
    /// What the user sees; a WCX module has no version the ABI can report.
    pub module_version: String,
    pub abi: String,
    pub abi_version: String,
    pub machine: Machine,
    pub file: String,
    pub sha256: String,
    /// The user's choice; the ABI does not name the module's file types.
    pub extensions: Vec<String>,
}

pub const MODULE_SCHEMA: &str = "arcforge.windows-module";
pub const WCX_ABI: &str = "wcx";
/// The interface version of the reference the declarations follow.
pub const WCX_ABI_VERSION: &str = "2.21";

/// What the worker's `hello` must say.
#[derive(Clone, Debug)]
pub struct Expected {
    pub provider: Identity,
    pub formats: Vec<Format>,
    pub module: Option<Machine>,
}

impl Expected {
    pub fn check(&self, hello: &Hello) -> Result<(), String> {
        if hello.provider != self.provider {
            return Err(format!(
                "the worker is \"{} {}\" and the installed one is \"{} {}\"",
                hello.provider.id.escape_debug(),
                hello.provider.version.escape_debug(),
                self.provider.id,
                self.provider.version
            ));
        }
        match (&hello.backend, self.module) {
            (Backend::Native, None) => {}
            (
                Backend::WindowsModule {
                    abi,
                    abi_version,
                    machine,
                    ..
                },
                Some(expected),
            ) if abi == WCX_ABI && abi_version == WCX_ABI_VERSION && machine == expected.name() => {
            }
            _ => return Err("the worker runs another kind of backend than installed".into()),
        }
        if hello.formats.is_empty() {
            return Err("the worker offers no format".into());
        }
        for format in &hello.formats {
            let installed = self.formats.iter().find(|known| known.id == format.id);
            let within = installed.is_some_and(|known| {
                format
                    .operations
                    .iter()
                    .all(|operation| known.operations.contains(operation))
            });
            if !within {
                return Err(format!(
                    "the worker offers more for \"{}\" than its manifest",
                    format.id.escape_debug()
                ));
            }
        }
        Ok(())
    }

    /// Stands in until the worker's own `hello` was checked.
    pub(crate) fn placeholder(&self) -> Hello {
        Hello {
            protocol: 0,
            provider: self.provider.clone(),
            backend: Backend::Native,
            formats: Vec::new(),
            requires: Vec::new(),
        }
    }
}

impl ProviderManifest {
    pub fn parse(json: &[u8]) -> Result<Self, String> {
        let manifest: Self =
            serde_json::from_slice(json).map_err(|error| format!("not a manifest: {error}"))?;
        check_schema(&manifest.schema, PROVIDER_SCHEMA, manifest.version)?;
        check_id(&manifest.id)?;
        if manifest.protocol.min > manifest.protocol.max {
            return Err("its protocol range is empty".into());
        }
        if manifest.protocol.min > PROTOCOL.max || manifest.protocol.max < PROTOCOL.min {
            return Err(format!(
                "it speaks protocol versions {} to {}, and this host {} to {}",
                manifest.protocol.min, manifest.protocol.max, PROTOCOL.min, PROTOCOL.max
            ));
        }
        if manifest.formats.is_empty() {
            return Err("it names no format".into());
        }
        for format in &manifest.formats {
            check_id(&format.id)?;
            check_extensions(&format.extensions)?;
            for signature in &format.signatures {
                let bytes = from_hex(&signature.hex).ok_or("a signature is not hexadecimal")?;
                // Detection looks at the first 512 bytes.
                if bytes.len() < 2 || signature.offset as usize + bytes.len() > 512 {
                    return Err("a signature is shorter than 2 bytes or past byte 512".into());
                }
            }
            if !format.operations.contains(&Operation::List) {
                return Err("a format without \"list\" cannot be opened".into());
            }
        }
        for program in &manifest.programs {
            check_file(&program.path)?;
            check_digest(&program.sha256)?;
        }
        Ok(manifest)
    }

    /// The program for this computer, with its digest checked, and what its
    /// `hello` must say.
    pub fn select(&self, folder: &Path) -> Result<(PathBuf, Expected), String> {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        let program = self
            .programs
            .iter()
            .find(|program| program.os == os && program.arch == arch)
            .ok_or_else(|| format!("it has no program for {os} on {arch}"))?;
        let path = folder.join(&program.path);
        read_checked(&path, &program.sha256)?;
        Ok((path, self.expected()))
    }

    pub fn expected(&self) -> Expected {
        Expected {
            provider: Identity {
                id: self.id.clone(),
                version: self.provider_version.clone(),
            },
            formats: self
                .formats
                .iter()
                .map(|format| Format {
                    id: format.id.clone(),
                    operations: format.operations.clone(),
                })
                .collect(),
            module: None,
        }
    }
}

impl ModuleRecord {
    /// Describe the module at `path` as the user adds it. Nothing of it runs.
    pub fn for_module(path: &Path, id: &str, extensions: &[&str]) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|error| format!("cannot be read: {error}"))?;
        let record = Self {
            schema: MODULE_SCHEMA.into(),
            version: 1,
            id: id.into(),
            module_version: "unknown".into(),
            abi: WCX_ABI.into(),
            abi_version: WCX_ABI_VERSION.into(),
            machine: pe::library_machine(&bytes)?,
            file: path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("its file name is not Unicode")?
                .into(),
            sha256: digest(&bytes),
            extensions: extensions.iter().map(|&name| name.into()).collect(),
        };
        record.check()?;
        Ok(record)
    }

    pub fn check(&self) -> Result<(), String> {
        check_schema(&self.schema, MODULE_SCHEMA, self.version)?;
        check_id(&self.id)?;
        if self.abi != WCX_ABI || self.abi_version != WCX_ABI_VERSION {
            return Err(format!(
                "this host has no worker for the module interface {} {}",
                self.abi.escape_debug(),
                self.abi_version.escape_debug()
            ));
        }
        check_file(&self.file)?;
        check_digest(&self.sha256)?;
        check_extensions(&self.extensions)
    }

    /// The module's bytes, if they are still the ones the user added and fit
    /// a worker built for `worker`.
    pub fn load(&self, folder: &Path, worker: Machine) -> Result<Vec<u8>, String> {
        self.check()?;
        if self.machine != worker {
            return Err(format!(
                "the module is for {} and the worker for {}",
                self.machine.name(),
                worker.name()
            ));
        }
        let bytes = read_checked(&folder.join(&self.file), &self.sha256)?;
        if pe::library_machine(&bytes)? != self.machine {
            return Err("its record names another machine than its header".into());
        }
        Ok(bytes)
    }

    pub fn format_id(&self) -> String {
        format!("{}.archive", self.id)
    }

    pub fn expected(&self) -> Expected {
        Expected {
            provider: Identity {
                id: self.id.clone(),
                version: self.module_version.clone(),
            },
            formats: vec![Format {
                id: self.format_id(),
                operations: vec![Operation::List, Operation::Read],
            }],
            module: Some(self.machine),
        }
    }
}

pub fn digest(bytes: &[u8]) -> String {
    to_hex(&Sha256::digest(bytes))
}

fn read_checked(path: &Path, sha256: &str) -> Result<Vec<u8>, String> {
    let shown = path.display();
    let bytes = std::fs::read(path).map_err(|error| format!("{shown} cannot be read: {error}"))?;
    if digest(&bytes) == sha256 {
        Ok(bytes)
    } else {
        Err(format!("{shown} changed since it was installed"))
    }
}

fn check_schema(schema: &str, expected: &str, version: u32) -> Result<(), String> {
    if schema != expected || version != 1 {
        return Err(format!(
            "its schema is \"{} {version}\" and not \"{expected} 1\"",
            schema.escape_debug()
        ));
    }
    Ok(())
}

/// Reverse-domain names keep apart from ArcForge's own IDs, which have no dot.
fn check_id(id: &str) -> Result<(), String> {
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if id.len() <= 128 && id.contains('.') && id.split('.').all(part) {
        Ok(())
    } else {
        Err(format!("\"{}\" is not a provider ID", id.escape_debug()))
    }
}

/// One plain file name: no folder, drive, stream or option.
fn check_file(name: &str) -> Result<(), String> {
    let mut parts = Path::new(name).components();
    let single = matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none();
    let plain = name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if single && plain && !name.starts_with('-') && !name.ends_with('.') {
        Ok(())
    } else {
        Err(format!(
            "\"{}\" is not a plain file name",
            name.escape_debug()
        ))
    }
}

fn check_digest(digest: &str) -> Result<(), String> {
    match from_hex(digest) {
        Some(bytes) if bytes.len() == 32 => Ok(()),
        _ => Err("a SHA-256 is not 64 lowercase hexadecimal digits".into()),
    }
}

fn check_extensions(extensions: &[String]) -> Result<(), String> {
    let valid = |name: &String| {
        (1..=16).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    if extensions.iter().all(valid) {
        Ok(())
    } else {
        Err("a file name extension is not 1 to 16 lowercase letters or digits".into())
    }
}
