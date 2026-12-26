//! The one inline module the script lists by path.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
pub(crate) mod test_support {
    pub fn one() -> i32 {
        1
    }
}
