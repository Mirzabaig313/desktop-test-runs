//! `cfg(all(test, ...))` is a test module as well.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(all(test, feature = "extra"))]
mod helpers {
    pub fn one() -> i32 {
        1
    }
}
