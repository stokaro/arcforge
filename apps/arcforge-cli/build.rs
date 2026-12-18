fn main() {
    // Windows gives a program's main thread 1 MiB of stack, Linux and macOS
    // 8 MiB. afc works on its main thread, and a debug build of the codec
    // self-check alone takes about 800 KiB there (Deflate64's decoder holds
    // its 256 KiB window by value), so the same command that runs on the
    // other systems overflowed on Windows. Reserve 8 MiB there too.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => println!("cargo:rustc-link-arg-bin=afc=/STACK:8388608"),
            Ok("gnu") => println!("cargo:rustc-link-arg-bin=afc=-Wl,--stack,8388608"),
            _ => {}
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}
