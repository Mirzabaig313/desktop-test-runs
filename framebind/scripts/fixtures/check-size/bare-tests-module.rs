//! A module named `tests` without `#[cfg(test)]` is still an inline test module.
pub fn double(x: i32) -> i32 {
    x * 2
}

mod tests {
    #[test]
    fn doubles() {
        assert_eq!(super::double(2), 4);
    }
}
