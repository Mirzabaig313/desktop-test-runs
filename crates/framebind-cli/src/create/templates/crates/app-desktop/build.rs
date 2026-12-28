//! Links the icon, the version and the manifest into the Windows program, and keeps it from loading
//! a DLL that someone put beside it. Does nothing on other systems.

use std::path::Path;

/// Set by `framebind build windows`. A plain `cargo build` makes a program without an icon.
const RESOURCES: &str = "FRAMEBIND_WINDOWS_RESOURCES";

/// The protections below need the linker of the MSVC toolchain.
const GNU_WARNING: &str = "Rust's GNU toolchain builds this program without the C runtime inside \
    it and without the flag that keeps a DLL next to it from loading. For a program you give away, \
    run rustup set default-host x86_64-pc-windows-msvc (or aarch64-pc-windows-msvc) and build again";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={RESOURCES}");
    if !is_set_to("CARGO_CFG_TARGET_OS", "windows") {
        return;
    }
    if !is_set_to("CARGO_CFG_TARGET_ENV", "msvc") {
        println!("cargo:warning={GNU_WARNING}");
        return;
    }
    // LOAD_LIBRARY_SEARCH_SYSTEM32: DLLs load from Windows' own folder only.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    if let Some(file) = resource_file() {
        println!("cargo:rerun-if-changed={file}");
        println!("cargo:rustc-link-arg-bins={file}");
    }
}

fn is_set_to(name: &str, value: &str) -> bool {
    std::env::var_os(name).is_some_and(|found| found == value)
}

/// The file [`RESOURCES`] names. It must be inside the app's `target` folder.
fn resource_file() -> Option<String> {
    let given = std::env::var_os(RESOURCES).filter(|value| !value.is_empty())?;
    let crate_folder = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it");
    let file = Path::new(&given);
    let target = Path::new(&crate_folder).join("../../target").canonicalize();
    let real = file.canonicalize();
    let is_inside = match (&target, &real) {
        (Ok(target), Ok(real)) => real.starts_with(target) && real.is_file(),
        _ => false,
    };
    // cargo would read what follows a line break as another instruction.
    let text = file
        .to_str()
        .filter(|text| !text.contains(char::is_control))
        .filter(|_| file.is_absolute() && is_inside);
    let Some(text) = text else {
        panic!("{RESOURCES} names no file inside the app's target folder");
    };
    Some(text.to_owned())
}
