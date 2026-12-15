//! An attribute string with an unbalanced bracket does not hide the module after it.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
#[doc = "Helpers [ for the tests."]
mod helpers {
    pub fn one() -> i32 {
        1
    }
}
