//! An inline test module behind a second, multi-line attribute.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
#[expect(
    clippy::unwrap_used,
    reason = "tests may unwrap"
)]
mod helpers {
    pub fn one() -> i32 {
        1
    }
}
