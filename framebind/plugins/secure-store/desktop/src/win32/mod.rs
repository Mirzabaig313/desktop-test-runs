//! Windows' own calls. No call keeps a pointer that it is given.

pub(crate) mod dpapi;
pub(crate) mod files;

#[cfg(test)]
mod tests;

/// The code as `GetLastError` gave it.
fn code_of(error: &windows::core::Error) -> u32 {
    crate::blob::codes::of_hresult(error.code().0)
}
