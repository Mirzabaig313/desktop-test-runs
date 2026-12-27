//! What the app and the user share: the app's names, and the folder with the notes and commands.

use std::path::PathBuf;

/// The app's id. Its folder in the local app data is this in lower case.
pub const APP_ID: &str = "Example.FramebindStartTest";

pub const TITLE: &str = "Start test";

/// The number of the notification the app shows, and the place it carries.
pub const NOTIFICATION: u32 = 3;
pub const PLACE: u32 = 7;

/// What the notification says.
pub const HEADLINE: &str = "The first notification";

/// The app's own end, when nobody closes it.
pub const MAX_LIFE_S: u64 = 150;

/// The notes of all copies and the commands to them, beside the program: a copy that Windows starts
/// has another environment and another working folder.
pub fn folder() -> PathBuf {
    let program = std::env::current_exe().expect("a program");
    program.with_file_name("start-app-notes")
}
