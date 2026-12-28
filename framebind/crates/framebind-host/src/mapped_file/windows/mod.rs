//! Mapped font files on Windows.
//!
//! A file is mapped only from a folder the host names, and only if nobody but the system and its
//! administrators can change it. The owner and the access list are read through the handle that is
//! mapped (`view`) and judged as plain bytes (`security`), which is tested on every system.

mod security;
#[cfg(target_os = "windows")]
mod view;

#[cfg(target_os = "windows")]
pub use view::{MappedFile, only_administrators_change_folder};

#[cfg(test)]
mod tests;
