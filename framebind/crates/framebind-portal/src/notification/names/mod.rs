//! The app in the names of its notifications, and the desktop whose portal puts posts beside each
//! other.

#[cfg(test)]
mod tests;

/// The longest name of the app in a notification's, in bytes.
const MAX_NAME_BYTES: usize = 128;

/// The program's file name.
pub(super) fn program_name() -> String {
    let program = std::env::current_exe().unwrap_or_default();
    let program = program.file_name().unwrap_or_default().to_string_lossy();
    program.into_owned()
}

/// Whether this desktop's portal puts a post beside the one it replaces: Plasma's does.
pub(super) fn stacks_posts() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    is_plasma(&desktop)
}

/// Whether `desktop`, the names in `XDG_CURRENT_DESKTOP`, is KDE's Plasma, whose portal
/// (`xdg-desktop-portal-kde` 5.27 to 6.6, `src/notification.cpp`) makes a new notification for
/// every post, also one of a known name, and removes the newest alone. An expired one goes to
/// Plasma's history, out of the portal's reach, unless its priority is low. So there a show first
/// removes the post it replaces, and every post is of low priority, which Plasma still shows.
fn is_plasma(desktop: &str) -> bool {
    let mut names = desktop.split(':');
    names.any(|name| name.eq_ignore_ascii_case("KDE"))
}

/// The app in the names of its notifications: its id, else the program's file name, in characters
/// that every portal and desktop takes as they are, of [`MAX_NAME_BYTES`] bytes at most. Programs
/// that the portal knows by no id would share the names without it, and take each other's away.
pub(super) fn app_name(app_id: Option<&str>, program: &str) -> String {
    // What Linux adds to the path of a program whose file an update replaced.
    let program = program.strip_suffix(" (deleted)").unwrap_or(program);
    let name = app_id.unwrap_or(program);
    let is_safe = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let safe = name.chars().map(|c| if is_safe(c) { c } else { '_' });
    safe.take(MAX_NAME_BYTES).collect()
}
