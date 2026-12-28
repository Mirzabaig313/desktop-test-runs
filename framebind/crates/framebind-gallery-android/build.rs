//! Makes a missing `framebind_android::app!` a link error. Rust links Android cdylibs without
//! `--no-undefined`, so the app would otherwise fail at `System.loadLibrary`.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg-cdylib=-Wl,--no-undefined");
    }
}
