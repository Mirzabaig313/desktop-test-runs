//! What the Windows linker gets beside the code: a flag that keeps a DLL planted next to the
//! program from loading, and the resource file (icon, version, manifest) the framebind tool made.
//! Rust's GNU toolchain for Windows gets neither, and a warning says so. For any other target the
//! script adds nothing.

use std::path::Path;

/// The variable the framebind tool names the resource file in. Without it (a plain `cargo build`)
/// the program has no icon, and still has the flag.
const RESOURCES: &str = "FRAMEBIND_WINDOWS_RESOURCES";

/// What a build with the GNU toolchain lacks. The static runtime is set in `.cargo/config.toml`, for
/// the MSVC toolchain only.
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
    // 0x800 is LOAD_LIBRARY_SEARCH_SYSTEM32: the DLLs the program names load from Windows' own
    // folder only, never from the folder the program is in.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    if let Some(file) = resource_file() {
        println!("cargo:rerun-if-changed={file}");
        println!("cargo:rustc-link-arg-bins={file}");
    }
}

fn is_set_to(name: &str, value: &str) -> bool {
    std::env::var_os(name).is_some_and(|found| found == value)
}

/// The file [`RESOURCES`] names, for the linker's command line: a file inside the app's own
/// `target` folder, links followed, and nothing else. Any other value stops the build.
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
    // A line break in the name would start a line of its own for cargo to read.
    let text = file
        .to_str()
        .filter(|text| !text.contains(char::is_control))
        .filter(|_| file.is_absolute() && is_inside);
    let Some(text) = text else {
        panic!("{RESOURCES} names no file inside the app's target folder");
    };
    Some(text.to_owned())
}
