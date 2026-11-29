fn main() {
    // rfd's custom Windows button labels use TaskDialogIndirect, which is
    // exported by Common Controls v6 only when the executable opts into it.
    // All supported Windows release targets use MSVC; no host-side resource
    // compiler or additional build dependency is needed.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=arcforge=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=arcforge=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
    println!("cargo:rerun-if-changed=build.rs");
}
