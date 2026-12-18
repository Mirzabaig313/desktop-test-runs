//! The window's size and state over fake calls of Windows, and on Windows a real window
//! (`win32`).

mod show;
mod sizing;
mod state;
mod table;
#[cfg(target_os = "windows")]
mod win32;
