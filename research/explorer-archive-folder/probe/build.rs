// cldapi.dll and ProjectedFSLib.dll are missing where the Cloud Files filter
// or the ProjFS optional component is not installed (Server Core, or ProjFS
// not enabled). Load them on first use, so the other commands still run.
fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.ends_with("-pc-windows-msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:cldapi.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:ProjectedFSLib.dll");
        println!("cargo:rustc-link-lib=delayimp");
    }
}
