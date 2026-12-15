//! Rehearse the Mac App Store installer with a verified universal development bundle.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;

use super::{
    Manifest, backends, exclusions, read_small, relative_files, same_directory, source_state,
};
use super::{universal, unpack::Directory};
use crate::package::{hash_file, quicklook};
use crate::{Options, Result};

struct StoreVersion<'a> {
    release: &'a str,
    build: &'a str,
}

impl<'a> StoreVersion<'a> {
    fn parse(options: &'a Options) -> Result<Self> {
        let release = options
            .store_version
            .as_deref()
            .ok_or("provide --store-version X.Y.Z")?;
        let build = options
            .store_build
            .as_deref()
            .ok_or("provide --store-build BUILD")?;
        let parts = release.split('.').collect::<Vec<_>>();
        if parts.len() != 3 || !parts.iter().all(|part| canonical_number(part)) {
            return Err("--store-version requires three dot-separated decimal integers without leading zeros".into());
        }
        let parts = build.split('.').collect::<Vec<_>>();
        if parts.len() > 3
            || parts[0] == "0"
            || !parts
                .iter()
                .zip([4, 2, 2])
                .all(|(part, limit)| part.len() <= limit && canonical_number(part))
        {
            return Err("--store-build requires a positive build number with up to three components (4, 2, and 2 decimal digits)".into());
        }
        Ok(Self { release, build })
    }

    /// Both layouts already passed the exact development plist check. Change
    /// the two version fields and keep all other declarations byte for byte.
    fn set(&self, plist: &Path) -> Result<()> {
        let mut text = fs::read_to_string(plist)?;
        let developed = super::VERSION.split('-').next().unwrap_or(super::VERSION);
        for (key, value) in [
            ("CFBundleShortVersionString", self.release),
            ("CFBundleVersion", self.build),
        ] {
            let old = format!("<key>{key}</key><string>{developed}</string>");
            if text.matches(&old).count() != 1 {
                return Err(
                    format!("the verified development plist must have exactly one {key}").into(),
                );
            }
            text = text.replace(&old, &format!("<key>{key}</key><string>{value}</string>"));
        }
        fs::write(plist, text)?;
        Ok(())
    }
}

fn canonical_number(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value.len() == 1 || !value.starts_with('0'))
        && value.parse::<u32>().is_ok()
}

pub(crate) fn validate_options(options: &Options) -> Result<()> {
    if !options.variant().sandboxed() {
        return Err(
            "choose --variant app-store or --variant unpacker-free for the Store installer".into(),
        );
    }
    StoreVersion::parse(options)?;
    if options.report.is_none() {
        return Err("package-store-installer-dev requires --report NEW_DIR".into());
    }
    Ok(())
}

pub(crate) fn rehearse(root: &Path, options: &Options) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("a Store installer requires macOS productbuild and pkgutil".into());
    }
    let version = StoreVersion::parse(options)?;
    let output = options.report.as_ref().ok_or("provide --report NEW_DIR")?;
    if output.symlink_metadata().is_ok() {
        return Err("the Store installer output directory must be new".into());
    }
    let manifest = Manifest::load(root)?.for_macos_variant(options.variant())?;
    let target = &manifest.universal;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let (commit, dirty) = source_state(root)?;
    let parts = universal::parts(root, &dist, &manifest, commit.as_deref(), dirty)?;
    let delivery = universal::inspect(root, &dist, &manifest, &parts, commit.as_deref(), dirty)?;
    let staged = &delivery.directory.0;
    quicklook::verify_signatures(staged, target, false)?;
    backends::check_components(staged, target)?;
    exclusions::check(root, staged, target)?;

    let application = target.variant.application();
    // Restamp the privately unpacked verification references as well. The
    // existing universal comparator can then prove every resource and code
    // slice survived; neither the universal ZIP nor a thin ZIP is modified.
    for directory in std::iter::once(staged).chain(parts.iter().map(|part| &part.directory.0)) {
        version.set(&directory.join(application.contents("Info.plist")))?;
        if target.variant.has_quick_look_extension() {
            version.set(&directory.join(quicklook::APPEX).join("Contents/Info.plist"))?;
        }
    }
    quicklook::sign_ad_hoc(root, staged, target)?;
    let slices = universal::compare(staged, &parts)?;

    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let work = Directory::new_in(parent)?;
    let name = format!(
        "{}-{}-{}-development.pkg",
        target.variant.name(),
        version.release,
        version.build
    );
    let installer = work.0.join(&name);
    let app = staged.join(application.bundle);
    let minimum = target.minimum_macos()?;
    let requirements = work.0.join("Requirements.plist");
    fs::write(
        &requirements,
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>arch</key><array><string>arm64</string><string>x86_64</string></array><key>os</key><array><string>{minimum}</string></array></dict></plist>\n"
        ),
    )?;
    crate::run(
        Command::new("/usr/bin/productbuild")
            .arg("--product")
            .arg(&requirements)
            .arg("--component")
            .arg(&app)
            .arg("/Applications")
            .arg(&installer),
    )?;
    let expanded = work.0.join("installer");
    crate::run(
        Command::new("/usr/sbin/pkgutil")
            .arg("--expand-full")
            .arg(&installer)
            .arg(&expanded),
    )?;
    let component_name = format!("{}.pkg", application.identifier);
    let components = fs::read_dir(&expanded)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<std::io::Result<std::collections::BTreeSet<_>>>()?;
    if components != ["Distribution".into(), component_name.as_str().into()].into() {
        return Err(
            "the Store product must contain exactly one component and its Distribution".into(),
        );
    }
    let component = expanded.join(component_name);
    let distribution = read_small(&expanded.join("Distribution"), 64 * 1024)?;
    let distribution = std::str::from_utf8(&distribution)?;
    if !distribution.contains("require-scripts=\"false\"")
        || !distribution.contains("hostArchitectures=\"arm64,x86_64\"")
        || !distribution.contains(&format!("<os-version min=\"{minimum}\"/>"))
    {
        return Err(
            "the Store installer architecture, macOS minimum or script policy differs from the app"
                .into(),
        );
    }
    let info = read_small(&component.join("PackageInfo"), 64 * 1024)?;
    let info = std::str::from_utf8(&info)?;
    if ![
        "install-location=\"/Applications\"".to_owned(),
        format!("identifier=\"{}\"", application.identifier),
        format!("CFBundleShortVersionString=\"{}\"", version.release),
        format!("CFBundleVersion=\"{}\"", version.build),
    ]
    .iter()
    .all(|field| info.contains(field))
    {
        return Err(
            "the Store installer component metadata differs from the chosen application".into(),
        );
    }
    let payload = component.join("Payload");
    let installed = payload.join(application.bundle);
    let expected = relative_files(&app, &app)?;
    let expected = expected
        .into_iter()
        .map(|path| format!("{}/{path}", application.bundle))
        .collect();
    if relative_files(&payload, &payload)? != expected {
        return Err(
            "the Store installer payload must contain only the verified application".into(),
        );
    }
    same_directory(&app, &installed)?;
    quicklook::verify_signatures(&payload, target, false)?;
    let evidence = json!({
        "schema_version": 1,
        "kind": "mac-app-store-installer-rehearsal",
        "application_signature": "ad-hoc",
        "installer_signature": "unsigned",
        "bundle_id": application.identifier,
        "install_location": "/Applications",
        "minimum_macos": minimum,
        "store_version": version.release,
        "store_build": version.build,
        "input": { "archive": target.filename(), "sha256": delivery.digest, "build": delivery.build },
        "slices": slices,
        "installer": { "filename": name, "sha256": hash_file(&installer)? },
    });
    let report = work.0.join("INSTALLER-INFO.json");
    fs::write(&report, serde_json::to_vec_pretty(&evidence)?)?;
    fs::create_dir(output)?;
    let published = output.join(&name);
    let result = fs::hard_link(&installer, &published).and_then(|()| {
        fs::hard_link(&report, output.join("INSTALLER-INFO.json")).inspect_err(|_| {
            let _ = fs::remove_file(&published);
        })
    });
    if let Err(error) = result {
        let _ = fs::remove_dir(output);
        return Err(error.into());
    }
    println!(
        "Verified unsigned Store installer rehearsal: {}",
        published.display()
    );
    Ok(())
}
