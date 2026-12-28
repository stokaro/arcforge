//! Make the Mac App Store installer from a verified universal development
//! bundle: unsigned for a rehearsal, or signed with the identities that
//! `scripts/mas_package.py` has put into a temporary keychain.

use std::fs;
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};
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

/// What signs a package for App Store Connect. The caller owns the keychain
/// and the files; nothing here is a secret.
struct Signing {
    /// The SHA-1 of the application certificate, as `codesign` takes it.
    application: String,
    /// The name of the installer certificate, as `productbuild` takes it. A
    /// rehearsal has none, because `productbuild` refuses a test certificate.
    installer: Option<String>,
    keychain: PathBuf,
    profile: PathBuf,
}

impl Signing {
    fn load(path: &Path) -> Result<Self> {
        let value: serde_json::Value = serde_json::from_slice(&read_small(path, 16 * 1024)?)?;
        let text = |key: &str| {
            value[key]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("{} has no {key}", path.display()))
        };
        let signing = Self {
            application: text("application_identity")?,
            installer: match value.get("installer_identity") {
                Some(serde_json::Value::Null) => None,
                _ => Some(text("installer_identity")?),
            },
            keychain: text("keychain")?.into(),
            profile: text("profile")?.into(),
        };
        // An ad hoc signature, "-", or a name that two certificates share
        // must not slip in here.
        if signing.application.len() != 40
            || !signing
                .application
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("application_identity must be the SHA-1 of a certificate".into());
        }
        super::regular_file(&signing.keychain)?;
        super::regular_file(&signing.profile)?;
        Ok(signing)
    }
}

/// Where macOS looks for the profile that allows the entitlements.
const PROFILE: &str = "embedded.provisionprofile";

fn canonical_number(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value.len() == 1 || !value.starts_with('0'))
        && value.parse::<u32>().is_ok()
}

pub(crate) fn validate_options(command: &str, options: &Options) -> Result<()> {
    if !options.variant().sandboxed() {
        return Err(
            "choose --variant app-store or --variant unpacker-free for the Store installer".into(),
        );
    }
    StoreVersion::parse(options)?;
    if options.report.is_none() {
        return Err(format!("{command} requires --report NEW_DIR").into());
    }
    if command == "package-store-installer" && options.store_signing.is_none() {
        return Err(
            "package-store-installer requires --store-signing FILE; scripts/mas_package.py starts it. Use package-store-installer-dev for an unsigned rehearsal"
                .into(),
        );
    }
    Ok(())
}

/// Make the installer: signed when the options name a signature, otherwise an
/// unsigned rehearsal around an ad hoc signed application.
pub(crate) fn package(root: &Path, options: &Options) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("a Store installer requires macOS productbuild and pkgutil".into());
    }
    let version = StoreVersion::parse(options)?;
    let signing = options
        .store_signing
        .as_deref()
        .map(Signing::load)
        .transpose()?;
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
    if signing.is_some() && (dirty || commit.is_none()) {
        return Err("a package for App Store Connect needs a clean checkout of a commit".into());
    }
    let parts = universal::parts(root, &dist, &manifest, commit.as_deref(), dirty)?;
    let delivery = universal::inspect(root, &dist, &manifest, &parts, commit.as_deref(), dirty)?;
    let staged = &delivery.directory.0;
    quicklook::verify_signatures(staged, target, false)?;
    backends::check_components(staged, target)?;
    exclusions::check(root, staged, target)?;

    let application = target.variant.application();
    // Restamp the privately unpacked verification references as well, and give
    // them the profile. The existing universal comparator can then prove every
    // resource and code slice survived; neither the universal ZIP nor a thin
    // ZIP is modified.
    for directory in std::iter::once(staged).chain(parts.iter().map(|part| &part.directory.0)) {
        version.set(&directory.join(application.contents("Info.plist")))?;
        if target.variant.has_quick_look_extension() {
            version.set(&directory.join(quicklook::APPEX).join("Contents/Info.plist"))?;
        }
        if let Some(signing) = &signing {
            fs::write(
                directory.join(application.contents(PROFILE)),
                read_small(&signing.profile, 1024 * 1024)?,
            )?;
        }
    }
    match &signing {
        Some(signing) => quicklook::sign_for_store(
            root,
            staged,
            target,
            &signing.application,
            &signing.keychain,
        )?,
        None => quicklook::sign_ad_hoc(root, staged, target)?,
    }
    let slices = universal::compare(staged, &parts)?;

    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let work = Directory::new_in(parent)?;
    let installer_identity = signing
        .as_ref()
        .and_then(|signing| Some((signing.installer.as_ref()?, &signing.keychain)));
    let name = format!(
        "{}-{}-{}{}.pkg",
        target.variant.name(),
        version.release,
        version.build,
        if installer_identity.is_some() {
            ""
        } else {
            "-development"
        }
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
    let mut productbuild = Command::new("/usr/bin/productbuild");
    productbuild
        .arg("--product")
        .arg(&requirements)
        .args([
            "--identifier",
            application.identifier,
            "--version",
            version.release,
        ])
        .arg("--component")
        .arg(&app)
        .arg("/Applications");
    if let Some((identity, keychain)) = installer_identity {
        productbuild
            .args(["--sign", identity])
            .arg("--keychain")
            .arg(keychain);
    }
    crate::run(productbuild.arg(&installer))?;
    let expanded = work.0.join("installer");
    crate::run(
        Command::new("/usr/sbin/pkgutil")
            .arg("--expand-full")
            .arg(&installer)
            .arg(&expanded),
    )?;
    verify_installer(&expanded, &app, application, &version, minimum)?;
    quicklook::verify_signatures(
        &expanded.join(format!("{}.pkg/Payload", application.identifier)),
        target,
        signing.is_some(),
    )?;
    let (kind, application_signature, installer_signature) =
        match (signing.is_some(), installer_identity.is_some()) {
            (_, true) => ("mac-app-store-installer", "distribution", "distribution"),
            (true, false) => (
                "mac-app-store-installer-rehearsal",
                "test-identity",
                "unsigned",
            ),
            (false, false) => ("mac-app-store-installer-rehearsal", "ad-hoc", "unsigned"),
        };
    let evidence = json!({
        "schema_version": 1,
        "kind": kind,
        "application_signature": application_signature,
        "installer_signature": installer_signature,
        "bundle_id": application.identifier,
        "install_location": "/Applications",
        "minimum_macos": minimum,
        "store_version": version.release,
        "store_build": version.build,
        "input": { "archive": target.filename(), "sha256": delivery.digest, "build": delivery.build },
        "slices": slices,
        "installer": { "filename": name, "sha256": hash_file(&installer)? },
    });
    let deliver = work.0.join("result");
    fs::create_dir(&deliver)?;
    fs::write(
        deliver.join("INSTALLER-INFO.json"),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    fs::rename(&installer, deliver.join(&name))?;
    publish(&deliver, output)?;
    println!(
        "Verified {}: {}",
        if installer_identity.is_some() {
            "signed Store installer"
        } else {
            "unsigned Store installer rehearsal"
        },
        output.join(&name).display()
    );
    Ok(())
}

fn verify_installer(
    expanded: &Path,
    app: &Path,
    application: crate::variant::Application,
    version: &StoreVersion<'_>,
    minimum: &str,
) -> Result<()> {
    let component_name = format!("{}.pkg", application.identifier);
    check_children(expanded, &["Distribution", &component_name])?;
    let component = expanded.join(&component_name);
    check_children(&component, &["Bom", "PackageInfo", "Payload"])?;
    super::regular_file(&component.join("Bom"))?;
    let distribution = read_small(&expanded.join("Distribution"), 64 * 1024)?;
    let info = read_small(&component.join("PackageInfo"), 64 * 1024)?;
    check_metadata(
        std::str::from_utf8(&distribution)?,
        std::str::from_utf8(&info)?,
        application,
        version,
        minimum,
        &component_name,
    )?;
    let payload = component.join("Payload");
    check_children(&payload, &[application.bundle])?;
    let installed = payload.join(application.bundle);
    plain_directory(&installed)?;
    let expected = relative_files(app, app)?;
    if relative_files(&installed, &installed)? != expected {
        return Err(
            "the Store installer payload must contain only the verified application".into(),
        );
    }
    same_directory(app, &installed)?;
    #[cfg(unix)]
    for path in expected {
        use std::os::unix::fs::PermissionsExt;
        let mode = |root: &Path| {
            fs::metadata(root.join(&path)).map(|metadata| metadata.permissions().mode() & 0o7777)
        };
        if mode(app)? != mode(&installed)? {
            return Err(format!("Installer payload permissions changed for {path}").into());
        }
    }
    Ok(())
}

fn plain_directory(path: &Path) -> Result<()> {
    if !path.symlink_metadata()?.is_dir() {
        return Err("a Store installer payload root must be a real directory".into());
    }
    Ok(())
}

fn check_children(path: &Path, names: &[&str]) -> Result<()> {
    plain_directory(path)?;
    let children = fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<std::io::Result<std::collections::BTreeSet<_>>>()?;
    if children != names.iter().map(|name| (*name).into()).collect() {
        return Err("unexpected files or components in the Store installer".into());
    }
    Ok(())
}

fn check_metadata(
    distribution: &str,
    component: &str,
    application: crate::variant::Application,
    version: &StoreVersion<'_>,
    minimum: &str,
    component_name: &str,
) -> Result<()> {
    let distribution = Document::parse(distribution)?;
    let component = Document::parse(component)?;
    let distribution = distribution.root_element();
    let product = only_child(distribution, "product");
    let options = only_child(distribution, "options");
    let minimum_os = only_child(distribution, "volume-check")
        .and_then(|node| only_child(node, "allowed-os-versions"))
        .and_then(|node| only_child(node, "os-version"));
    let link = format!("#{component_name}");
    let linked = distribution
        .children()
        .filter(|node| node.has_tag_name("pkg-ref"))
        .filter(|node| {
            node.attribute("id") == Some(application.identifier)
                && node.attribute("version") == Some(version.release)
        })
        .filter(|node| node.text().map(str::trim) == Some(link.as_str()))
        .count();
    let choice = distribution
        .children()
        .filter(|node| node.has_tag_name("choice"))
        .find(|node| node.attribute("id") == Some(application.identifier));
    let choice_id = choice
        .filter(|node| {
            node.attribute("enabled")
                .is_none_or(|value| value == "true")
                && node
                    .attribute("selected")
                    .is_none_or(|value| value == "true")
        })
        .and_then(|node| only_child(node, "pkg-ref"))
        .and_then(|node| node.attribute("id"));
    let in_outline = only_child(distribution, "choices-outline")
        .and_then(|outline| only_child(outline, "line"))
        .filter(|default| default.attribute("choice") == Some("default"))
        .and_then(|default| only_child(default, "line"))
        .is_some_and(|line| line.attribute("choice") == Some(application.identifier));
    let foreign_reference = distribution.descendants().any(|node| {
        node.has_tag_name("pkg-ref")
            && (node.attribute("id") != Some(application.identifier)
                || node.attribute("onConclusionScript").is_some()
                || node
                    .attribute("active")
                    .is_some_and(|value| value != "true"))
    });
    if !distribution.has_tag_name("installer-gui-script")
        || product.and_then(|node| node.attribute("id")) != Some(application.identifier)
        || product.and_then(|node| node.attribute("version")) != Some(version.release)
        || options.and_then(|node| node.attribute("require-scripts")) != Some("false")
        || options.and_then(|node| node.attribute("hostArchitectures")) != Some("arm64,x86_64")
        || minimum_os.and_then(|node| node.attribute("min")) != Some(minimum)
        || minimum_os.is_some_and(|node| node.attribute("before").is_some())
        || distribution
            .descendants()
            .any(|node| node.has_tag_name("script"))
        || linked != 1
        || choice_id != Some(application.identifier)
        || !in_outline
        || foreign_reference
    {
        return Err(
            "the Store Distribution does not describe the verified installer component".into(),
        );
    }
    let component = component.root_element();
    let bundle = only_child(component, "bundle");
    let bundle_path = format!("./{}", application.bundle);
    if !component.has_tag_name("pkg-info")
        || component.attribute("install-location") != Some("/Applications")
        || component.attribute("identifier") != Some(application.identifier)
        || component.attribute("version") != Some(version.release)
        || bundle.and_then(|node| node.attribute("id")) != Some(application.identifier)
        || bundle.and_then(|node| node.attribute("path")) != Some(&bundle_path)
        || bundle.and_then(|node| node.attribute("CFBundleShortVersionString"))
            != Some(version.release)
        || bundle.and_then(|node| node.attribute("CFBundleVersion")) != Some(version.build)
        || component
            .descendants()
            .any(|node| node.has_tag_name("scripts"))
    {
        return Err("the Store component metadata differs from the verified application".into());
    }
    Ok(())
}

fn only_child<'a, 'input>(node: Node<'a, 'input>, tag: &str) -> Option<Node<'a, 'input>> {
    let mut children = node.children().filter(|child| child.has_tag_name(tag));
    let child = children.next()?;
    children.next().is_none().then_some(child)
}

/// The package and report become visible together. An existing destination
/// is refused by the filesystem and is never part of temporary cleanup.
#[cfg(target_os = "macos")]
fn publish(staged: &Path, output: &Path) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, staged, CWD, output, RenameFlags::NOREPLACE)?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn publish(_: &Path, _: &Path) -> Result<()> {
    Err("a Store installer can only be published from macOS".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_metadata_binds_the_product_and_enabled_choice_to_the_payload() -> Result<()> {
        let distribution = r##"<installer-gui-script minSpecVersion="2">
            <product id="com.stokaro.arcforge" version="1.4.0"/>
            <options hostArchitectures="arm64,x86_64" require-scripts="false"/>
            <volume-check><allowed-os-versions><os-version min="11.0"/></allowed-os-versions></volume-check>
            <choices-outline><line choice="default"><line choice="com.stokaro.arcforge"/></line></choices-outline>
            <choice id="com.stokaro.arcforge"><pkg-ref id="com.stokaro.arcforge"/></choice>
            <pkg-ref id="com.stokaro.arcforge" version="1.4.0">#com.stokaro.arcforge.pkg</pkg-ref>
        </installer-gui-script>"##;
        let component = r#"<pkg-info identifier="com.stokaro.arcforge" version="1.4.0" install-location="/Applications">
            <bundle id="com.stokaro.arcforge" path="./ArcForge.app" CFBundleShortVersionString="1.4.0" CFBundleVersion="23.1"/>
        </pkg-info>"#;
        let check = |distribution: &str, component: &str| {
            check_metadata(
                distribution,
                component,
                crate::variant::Variant::AppStore.application(),
                &StoreVersion {
                    release: "1.4.0",
                    build: "23.1",
                },
                "11.0",
                "com.stokaro.arcforge.pkg",
            )
        };
        check(distribution, component)?;
        for (from, to) in [
            (
                "<product id=\"com.stokaro.arcforge\"",
                "<product id=\"another.product\"",
            ),
            ("version=\"1.4.0\"/>", "version=\"1.4.1\"/>"),
            ("#com.stokaro.arcforge.pkg", "#some.other.pkg"),
            ("<choice id=", "<choice enabled=\"false\" id="),
            ("arm64,x86_64", "x86_64"),
            ("min=\"11.0\"", "min=\"11.0\" before=\"15.0\""),
            ("<pkg-ref id=", "<pkg-ref active=\"false\" id="),
        ] {
            assert!(distribution.contains(from), "fixture must contain {from}");
            assert!(
                check(&distribution.replace(from, to), component).is_err(),
                "{from} -> {to}"
            );
        }
        assert!(check(distribution, &component.replace("23.1", "24")).is_err());
        assert!(
            check(
                distribution,
                &component.replace(
                    "</pkg-info>",
                    "<scripts><postinstall file=\"run\"/></scripts></pkg-info>"
                )
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn a_signature_names_a_certificate_a_keychain_and_a_profile() -> Result<()> {
        let folder = Directory::new()?;
        let keychain = folder.0.join("signing.keychain-db");
        let profile = folder.0.join("store.provisionprofile");
        fs::write(&keychain, b"keychain")?;
        fs::write(&profile, b"profile")?;
        let file = folder.0.join("signing.json");
        let good = json!({
            "application_identity": "0123456789abcdef0123456789ABCDEF01234567",
            "installer_identity": "3rd Party Mac Developer Installer: Test Only",
            "keychain": keychain,
            "profile": profile,
        });
        let load = |value: &serde_json::Value| -> Result<Signing> {
            fs::write(&file, serde_json::to_vec(value)?)?;
            Signing::load(&file)
        };
        assert_eq!(load(&good)?.profile, profile);
        // Only a rehearsal says that the installer stays unsigned.
        let mut rehearsal = good.clone();
        rehearsal["installer_identity"] = json!(null);
        assert_eq!(load(&rehearsal)?.installer, None);
        let mut incomplete = good.clone();
        incomplete
            .as_object_mut()
            .expect("an object")
            .remove("installer_identity");
        assert!(load(&incomplete).is_err());
        for (key, value) in [
            ("application_identity", json!("-")),
            ("application_identity", json!("Apple Distribution")),
            ("installer_identity", json!("")),
            ("keychain", json!(folder.0.join("missing"))),
            ("profile", json!(null)),
        ] {
            let mut bad = good.clone();
            bad[key] = value.clone();
            assert!(load(&bad).is_err(), "{key}: {value}");
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn installer_verification_refuses_a_link_to_another_payload_root() -> Result<()> {
        let parent = Directory::new()?;
        let genuine = parent.0.join("Payload");
        let alias = parent.0.join("AliasedPayload");
        fs::create_dir(&genuine)?;
        std::os::unix::fs::symlink(&genuine, &alias)?;
        check_children(&genuine, &[])?;
        assert!(check_children(&alias, &[]).is_err());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn publishing_the_verified_pair_does_not_replace_an_existing_directory() -> Result<()> {
        let parent = Directory::new()?;
        let staged = parent.0.join("result");
        let output = parent.0.join("output");
        fs::create_dir(&staged)?;
        fs::create_dir(&output)?;
        fs::write(staged.join("INSTALLER-INFO.json"), b"evidence")?;
        fs::write(staged.join("app.pkg"), b"payload")?;
        assert!(publish(&staged, &output).is_err());
        assert!(fs::read_dir(&output)?.next().is_none());
        assert_eq!(fs::read(staged.join("app.pkg"))?, b"payload");
        fs::remove_dir(&output)?;
        publish(&staged, &output)?;
        assert_eq!(fs::read(output.join("app.pkg"))?, b"payload");
        assert_eq!(fs::read(output.join("INSTALLER-INFO.json"))?, b"evidence");
        Ok(())
    }
}
