//! Two attributes and the module on one line.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)] #[expect(dead_code, reason = "a test helper")] mod helpers { pub fn one() -> i32 { 1 } }
