//! `#[cfg(test)]` on a function or an import is no module, and the module after it is not a
//! test module.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
fn only_in_tests() {}

#[cfg(test)]
use std::fmt::Debug;

mod sealed {
    pub trait Sealed {}
}

pub mod heap {
    pub fn count() -> usize {
        0
    }
}
