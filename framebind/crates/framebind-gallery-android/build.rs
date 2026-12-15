//! Makes a missing `framebind_android::app!` (or any other undefined symbol) a link error.
//! Rust links Android cdylibs without `--no-undefined`, so without this the library would link
//! and then fail at `System.loadLibrary` with `UnsatisfiedLinkError`.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg-cdylib=-Wl,--no-undefined");
    }
}
