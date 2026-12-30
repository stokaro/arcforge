//! Compile the Swift part into the store application. StoreKit 2 has no
//! interface for other languages. Every other build has only the Rust part, so
//! it needs no Swift compiler and has no code that could buy something.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCES: [&str; 3] = ["Store.swift", "StoreWindow.swift", "EntitlementRead.swift"];
const HEADER: &str = "arcforge_store.h";
const MODULE: &str = "ArcForgeStore";
/// Every interface that is used without a check exists there.
const MINIMUM_MACOS: &str = "12.0";

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by Cargo"));
    let sources = SOURCES.map(|name| root.join("swift").join(name));
    let header = root.join("include").join(HEADER);
    for path in sources.iter().chain([&header]) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    println!("cargo:rerun-if-env-changed=SDKROOT");
    let store = env::var("CARGO_CFG_ARCFORGE_VARIANT").is_ok_and(|variant| variant == "app-store");
    if store && env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "macos") {
        compile(&root, &sources, &header);
    }
}

fn compile(root: &Path, sources: &[PathBuf], header: &Path) {
    let architecture = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        other => panic!("no Swift target for {other:?}"),
    };
    let sdk = xcrun(&["--sdk", "macosx", "--show-sdk-path"]);
    let swiftc = PathBuf::from(xcrun(&["--find", "swiftc"]));
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("set by Cargo"));
    let library = output.join("libarcforge_store.a");
    let mut command = Command::new(&swiftc);
    command
        .args(["-emit-library", "-static", "-parse-as-library"])
        .args(["-module-name", MODULE, "-swift-version", "5"])
        .args(["-sdk", &sdk])
        .arg("-target")
        .arg(format!("{architecture}-apple-macos{MINIMUM_MACOS}"))
        .args(["-O", "-whole-module-optimization", "-warnings-as-errors"])
        .arg("-import-objc-header")
        .arg(header)
        .arg("-file-prefix-map")
        .arg(format!("{}=.", root.display()))
        .arg("-o")
        .arg(&library)
        .args(sources);
    let status = command.status().expect("the Swift compiler does not start");
    assert!(status.success(), "the Swift part does not compile");

    println!("cargo:rustc-link-search=native={}", output.display());
    println!("cargo:rustc-link-lib=static=arcforge_store");
    // The objects name the libraries of Swift that they need. Most are a part of
    // macOS; the toolchain has what an older one lacks.
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    if let Some(toolchain) = swiftc.ancestors().nth(2) {
        let libraries = toolchain.join("lib/swift/macosx");
        println!("cargo:rustc-link-search=native={}", libraries.display());
    }
    for framework in ["AppKit", "StoreKit", "SwiftUI"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}

fn xcrun(arguments: &[&str]) -> String {
    let output = Command::new("xcrun")
        .args(arguments)
        .output()
        .expect("xcrun does not start");
    assert!(output.status.success(), "xcrun {arguments:?} failed");
    let text = String::from_utf8(output.stdout).expect("a path in UTF-8");
    text.trim().to_owned()
}
