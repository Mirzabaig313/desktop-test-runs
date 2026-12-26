//! The tests are a file of their own: no inline module.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
mod tests;
