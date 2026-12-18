//! The name a program built against the shared library records: the
//! library's ABI version, 0 until 1.0. A change to the C ABI raises it,
//! and programs built against the old one do not load the new one.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match os.as_str() {
        "linux" => println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,libarcforge.so.0"),
        "macos" => {
            println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libarcforge.0.dylib")
        }
        _ => {}
    }
    println!("cargo:rerun-if-changed=build.rs");
}
