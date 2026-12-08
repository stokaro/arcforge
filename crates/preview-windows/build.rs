//! Embed a manifest naming Common Controls 6 into the DLL as resource 2
//! (ISOLATIONAWARE_MANIFEST_RESOURCE_ID). The loader binds the DLL's own
//! imports through it, and the view activates it while it creates its
//! controls, so they get version 6 and the visual style whatever the host
//! process's manifest says.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rustc-cdylib-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-cdylib-link-arg=/MANIFESTDEPENDENCY:type='win32' \
             name='Microsoft.Windows.Common-Controls' version='6.0.0.0' \
             processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}
