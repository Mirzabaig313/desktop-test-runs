//! The checks of this crate's own tests that make UIKit's document picker, which only the main
//! thread may do and a harness never does. They show nothing and need no window.
//!
//! It compiles the crate's sources again, since what it checks is private to them.

#![cfg_attr(
    all(target_os = "ios", target_abi = "macabi"),
    expect(
        dead_code,
        unused_imports,
        reason = "the crate's sources and its other tests, of which one check runs"
    )
)]

#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../../src/half.rs"]
mod half;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../../src/outcome.rs"]
mod outcome;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../../src/picker/mod.rs"]
mod picker;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../../src/presenter.rs"]
mod presenter;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../../src/source.rs"]
mod source;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../../src/tests/mod.rs"]
mod tests;
#[cfg(all(target_os = "ios", target_abi = "macabi"))]
#[path = "../../src/types.rs"]
mod types;

#[cfg(all(target_os = "ios", target_abi = "macabi"))]
fn main() {
    let mtm = objc2::MainThreadMarker::new().expect("main runs on the main thread");
    picker::tests::system::check_a_picker_let_go(mtm);
    println!("document_picker: passed");
}

#[cfg(not(all(target_os = "ios", target_abi = "macabi")))]
fn main() {
    println!("skipped: UIKit's document picker, as a Catalyst program");
}
