//! The WCX interface wants undecorated export names. On 32-bit Windows the
//! linker exports `__stdcall` functions as `_Name@bytes`, so each gets its
//! plain name here, as the reference does it with a `.def` file.

const EXPORTS: [(&str, u32); 9] = [
    ("OpenArchiveW", 4),
    ("ReadHeaderExW", 8),
    ("ProcessFileW", 16),
    ("CloseArchive", 4),
    ("SetProcessDataProcW", 8),
    ("SetChangeVolProcW", 8),
    ("GetPackerCaps", 0),
    ("GetBackgroundFlags", 0),
    ("PackSetDefaultParams", 4),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}"));
    if target("OS").as_deref() == Ok("windows") && target("ARCH").as_deref() == Ok("x86") {
        for (name, bytes) in EXPORTS {
            println!("cargo:rustc-link-arg-cdylib=/EXPORT:{name}=_{name}@{bytes}");
        }
    }
}
