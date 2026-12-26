//! A second inline module in the listed file is refused.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
pub(crate) mod test_support {
    pub fn one() -> i32 {
        1
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn doubles() {
        assert_eq!(super::double(2), 4);
    }
}
