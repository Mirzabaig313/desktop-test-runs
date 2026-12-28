#[cfg(test)]
mod tests;

/// The longest app part of a name, in bytes.
const MAX_NAME_BYTES: usize = 128;

pub(super) fn program_name() -> String {
    let program = std::env::current_exe().unwrap_or_default();
    let program = program.file_name().unwrap_or_default().to_string_lossy();
    program.into_owned()
}

pub(super) fn stacks_posts() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    is_plasma(&desktop)
}

/// Whether `desktop`, the value of `XDG_CURRENT_DESKTOP`, names KDE Plasma.
///
/// Its portal (`src/notification.cpp` in `xdg-desktop-portal-kde` 5.27 to 6.6) makes a new
/// notification for every post, even under a known name, and removes only the newest. An expired
/// one moves to Plasma's history, out of the portal's reach, unless its priority is low. So on
/// Plasma a show first removes the post it replaces, and every post has low priority.
fn is_plasma(desktop: &str) -> bool {
    let mut names = desktop.split(':');
    names.any(|name| name.eq_ignore_ascii_case("KDE"))
}

/// The app's part of the names: its id, else the program's file name. Characters that a portal or a
/// desktop could refuse become `_`. Without this part, programs that have no id would share names
/// and remove each other's notifications.
pub(super) fn app_name(app_id: Option<&str>, program: &str) -> String {
    // Linux adds this to the path of a program whose file was replaced.
    let program = program.strip_suffix(" (deleted)").unwrap_or(program);
    let name = app_id.unwrap_or(program);
    let is_safe = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let safe = name.chars().map(|c| if is_safe(c) { c } else { '_' });
    safe.take(MAX_NAME_BYTES).collect()
}
