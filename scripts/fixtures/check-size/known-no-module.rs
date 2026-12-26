//! The listed file after its inline module moved out: the entry must go.
pub fn double(x: i32) -> i32 {
    x * 2
}

#[cfg(test)]
mod test_support;
