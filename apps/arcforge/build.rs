// The file is in the CLI crate, whose package on crates.io must hold it.
#[path = "../arcforge-cli/version_resource.rs"]
mod version_resource;

fn main() {
    // rfd's custom Windows button labels use TaskDialogIndirect, which is
    // exported by Common Controls v6 only when the executable opts into it.
    // All supported Windows release targets use MSVC; no host-side resource
    // compiler or additional build dependency is needed.
    let application_icon = "../../assets/brand/arcforge.res";
    let notice = "../../NOTICE";
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        // Like afc, reserve 8 MiB for the initial thread. Building Settings
        // inside a native dispatcher callback exhausted the default stack
        // on both x64 and ARM64 in the debug desktop replay.
        println!("cargo:rustc-link-arg-bin=arcforge=/STACK:8388608");
        // Server Core can lack the Cloud Files component. Only the child
        // provider process needs it. It checks the system DLL before use.
        println!("cargo:rustc-link-arg-bin=arcforge=/DELAYLOAD:cldapi.dll");
        println!("cargo:rustc-link-lib=delayimp");
        let resources = resource_file(application_icon, notice);
        println!("cargo:rustc-link-arg-bin=arcforge={}", resources.display());
        println!("cargo:rustc-link-arg-bin=arcforge=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=arcforge=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
        // The application and its package must agree on every activatable class.
        if cfg!(feature = "winui") {
            let classes = std::path::PathBuf::from(
                std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"),
            )
            .join("winui.manifest");
            println!("cargo:rerun-if-changed=winui.manifest");
            println!(
                "cargo:rustc-link-arg-bin=arcforge=/MANIFESTINPUT:{}",
                classes.display()
            );
        }
    }
    println!("cargo:rerun-if-changed={application_icon}");
    println!("cargo:rerun-if-changed={notice}");
    println!("cargo:rerun-if-changed=../arcforge-cli/version_resource.rs");
    println!("cargo:rerun-if-changed=build.rs");
}

/// The icons of `assets/brand/arcforge.res` and a version resource made from
/// the Cargo version, in one resource file in OUT_DIR. Without the version
/// resource Windows calls the program `arcforge.exe`: as the sender of a
/// notification, in the notification settings, in Task Manager and in the
/// Details of its Properties. Windows has only the full variant (ArcForge
/// Unpacker is a macOS application), so the name is always ArcForge.
fn resource_file(icons: &str, notice: &str) -> std::path::PathBuf {
    let directory = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"),
    );
    let icons = directory.join(icons);
    let icons =
        std::fs::read(&icons).unwrap_or_else(|error| panic!("{}: {error}", icons.display()));
    let notice = directory.join(notice);
    let notice = std::fs::read_to_string(&notice)
        .unwrap_or_else(|error| panic!("{}: {error}", notice.display()));
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    let program = version_resource::Program {
        version: &version,
        description: version_resource::PRODUCT,
        internal_name: "arcforge",
        original_filename: "arcforge.exe",
        copyright: version_resource::copyright_line(&notice),
    };
    let file = version_resource::with_version(&icons, &program)
        .unwrap_or_else(|error| panic!("ArcForge's version resource: {error}"));
    let path = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"))
        .join("arcforge.res");
    std::fs::write(&path, file).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    path
}
