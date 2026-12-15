//! A comment between the attribute and the module does not hide it.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
// Helpers for the tests of `double`.
mod helpers {
    pub fn one() -> i32 {
        1
    }
}
