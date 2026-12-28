//! Makes a missing symbol an error of the build. Without this the app would build and then fail to
//! start with an `UnsatisfiedLinkError`.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg-cdylib=-Wl,--no-undefined");
    }
}
