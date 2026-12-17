//! The C library of crates/ffi: its header, written by cbindgen, and the
//! check that a library package works for a C and a Rust program (#397).

use std::fs;
use std::path::Path;

use crate::Result;

/// The committed header, relative to the workspace root.
pub(crate) const HEADER: &str = "crates/ffi/include/arcforge.h";

/// The header cbindgen writes from the crate's sources and settings.
fn generate(root: &Path) -> Result<String> {
    let crate_dir = root.join("crates/ffi");
    let config = cbindgen::Config::from_file(crate_dir.join("cbindgen.toml"))
        .map_err(|error| format!("crates/ffi/cbindgen.toml: {error}"))?;
    let bindings = cbindgen::Builder::new()
        .with_config(config)
        .with_src(crate_dir.join("src/lib.rs"))
        .generate()
        .map_err(|error| format!("cbindgen could not read crates/ffi: {error}"))?;
    let mut bytes = Vec::new();
    bindings.write(&mut bytes);
    Ok(String::from_utf8(bytes)?)
}

/// `cargo xtask library-header`: write the header.
pub(crate) fn write_header(root: &Path) -> Result<()> {
    let header = generate(root)?;
    let path = root.join(HEADER);
    fs::write(&path, header)?;
    println!("wrote {}", path.display());
    Ok(())
}

/// Part of `cargo xtask check`: the committed header is what cbindgen
/// writes from the committed sources.
pub(crate) fn check_header(root: &Path) -> Result<()> {
    let expected = generate(root)?;
    let committed = fs::read_to_string(root.join(HEADER))
        .map_err(|error| format!("{HEADER}: {error}; run cargo xtask library-header"))?;
    if committed.replace("\r\n", "\n") != expected {
        return Err(format!(
            "{HEADER} does not match crates/ffi; run cargo xtask library-header and commit it"
        )
        .into());
    }
    println!("library header matches crates/ffi");
    Ok(())
}
