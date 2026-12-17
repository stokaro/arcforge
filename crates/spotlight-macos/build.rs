//! The importer's library is loaded from its bundle by path, so its install
//! name records no folder of the machine that built it.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@loader_path/ArcForgeSpotlight");
    }
}
