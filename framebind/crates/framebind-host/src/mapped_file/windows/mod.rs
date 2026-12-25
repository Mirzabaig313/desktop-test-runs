//! Mapped font files on Windows, beside `mmap`'s of the other platforms.
//!
//! A file is mapped only when it lies below a folder the host names and nobody but the system and
//! its administrators can change it. The second half is asked of the open file, not of its path:
//! its owner and its access list are read through the very handle that is mapped (`view`), and
//! judged as plain bytes (`security`), which every machine's tests run.
//!
//! The Windows functions are declared here, as `mmap` is for the others: this crate takes no
//! Windows bindings.

mod security;
#[cfg(target_os = "windows")]
mod view;

#[cfg(target_os = "windows")]
pub use view::{MappedFile, only_administrators_change_folder};

#[cfg(test)]
mod tests;
