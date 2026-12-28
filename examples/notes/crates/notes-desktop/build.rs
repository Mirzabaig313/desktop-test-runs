//! Keeps the Windows program from loading a DLL that someone put beside it. Does nothing on other
//! systems.

fn main() {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|found| found == value);
    if is("CARGO_CFG_TARGET_OS", "windows") && is("CARGO_CFG_TARGET_ENV", "msvc") {
        // LOAD_LIBRARY_SEARCH_SYSTEM32: DLLs load from Windows' own folder only.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}
