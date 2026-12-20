#[path = "version_resource.rs"]
mod version_resource;

fn main() {
    // Windows gives a program's main thread 1 MiB of stack, Linux and macOS
    // 8 MiB. afc works on its main thread, and a debug build of the codec
    // self-check alone takes about 800 KiB there (Deflate64's decoder holds
    // its 256 KiB window by value), so the same command that runs on the
    // other systems overflowed on Windows. Reserve 8 MiB there too.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => {
                println!("cargo:rustc-link-arg-bin=afc=/STACK:8388608");
                link_version_resource();
            }
            Ok("gnu") => println!("cargo:rustc-link-arg-bin=afc=-Wl,--stack,8388608"),
            _ => {}
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=version_resource.rs");
    println!("cargo:rerun-if-changed=LICENSE");
}

/// Name afc in Windows: Task Manager and the Details of its Properties show
/// the product, publisher and version. The MSVC linker and lld-link take the
/// resource file as an input; the GNU linker would need it converted to an
/// object first, so a GNU build goes without.
fn link_version_resource() {
    let directory = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"),
    );
    let license = directory.join("LICENSE");
    let license = std::fs::read_to_string(&license)
        .unwrap_or_else(|error| panic!("{}: {error}", license.display()));
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    let program = version_resource::Program {
        version: &version,
        description: "ArcForge command line",
        internal_name: "afc",
        original_filename: "afc.exe",
        copyright: version_resource::copyright_line(&license),
    };
    let file = version_resource::with_version(&version_resource::EMPTY_ENTRY, &program)
        .unwrap_or_else(|error| panic!("afc's version resource: {error}"));
    let path =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("afc.res");
    std::fs::write(&path, file).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    println!("cargo:rustc-link-arg-bin=afc={}", path.display());
}
