//! A visibility with a path before a module named `tests`.
pub fn double(x: i32) -> i32 {
    x * 2
}

pub(in crate::double) mod tests {
    #[test]
    fn doubles() {
        assert_eq!(super::double(2), 4);
    }
}
