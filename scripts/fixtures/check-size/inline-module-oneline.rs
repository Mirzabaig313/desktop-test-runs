//! An inline test module with its attribute on the same line.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)] pub(crate) mod helpers { pub fn one() -> i32 { 1 } }
