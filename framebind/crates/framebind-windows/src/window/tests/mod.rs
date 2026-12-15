//! The window's size and state over fake calls of Windows, and on Windows a real window
//! (`win32`).

mod sizing;
mod state;
#[cfg(target_os = "windows")]
mod win32;
