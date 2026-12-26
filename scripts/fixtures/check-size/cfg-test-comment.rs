//! A trailing comment after the attribute does not hide the module.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)] // Helpers for the tests of `double`.
mod helpers {
    pub fn one() -> i32 {
        1
    }
}
