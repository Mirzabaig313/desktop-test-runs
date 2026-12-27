//! Why settings were not opened, changed or saved.

use std::fmt;

/// Why settings were not opened, changed or saved. `Display` gives a fixed sentence and never a
/// name, a value or a path.
///
/// The enum is `#[non_exhaustive]`: match it with a fallback arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SettingsError {
    /// The name of the settings is not 1 to [`MAX_SETTING_KEY_BYTES`](crate::MAX_SETTING_KEY_BYTES)
    /// characters of `a` to `z`, `0` to `9`, `.`, `_` and `-`, starts with a dot, or is one that
    /// Windows keeps for a device (`con`, `nul`, `com1` and the like, also with an ending). Such a
    /// name is refused on every platform.
    BadName,
    /// The key is not 1 to [`MAX_SETTING_KEY_BYTES`](crate::MAX_SETTING_KEY_BYTES) characters of
    /// `a` to `z`, `0` to `9`, `.`, `_` and `-`, or starts with a dot.
    BadKey,
    /// The number is not finite.
    NotFinite,
    /// The text is longer than [`MAX_SETTING_TEXT_BYTES`](crate::MAX_SETTING_TEXT_BYTES).
    TooLarge,
    /// The change would pass [`MAX_SETTINGS`](crate::MAX_SETTINGS) entries, or make a file larger
    /// than [`MAX_SETTINGS_FILE_BYTES`](crate::MAX_SETTINGS_FILE_BYTES).
    Full,
    /// The file is damaged, or is not a settings file.
    Corrupt,
    /// The file is a settings file of a later version than this crate reads.
    UnknownVersion,
    /// The host gave the app no folders.
    NoFolders,
    /// The folder is a symbolic link, not a folder, or another user's.
    FolderRefused,
    /// The system refused a read, a write or the thread that saves.
    Io,
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SettingsError::BadName => {
                "a settings name is 1 to 64 of a-z, 0-9, '.', '_', '-', no dot first, no device."
            }
            SettingsError::BadKey => {
                "a setting's key is 1 to 64 of a-z, 0-9, '.', '_' and '-', with no dot first."
            }
            SettingsError::NotFinite => "a setting's number is not finite.",
            SettingsError::TooLarge => "a setting's text is longer than 4096 bytes.",
            SettingsError::Full => "the settings have no room for the change.",
            SettingsError::Corrupt => "the settings file is damaged.",
            SettingsError::UnknownVersion => "the settings file is a newer version's.",
            SettingsError::NoFolders => {
                "the host gave the app no folders; Settings::open_in takes a folder."
            }
            SettingsError::FolderRefused => "the settings folder is a link or not the user's own.",
            SettingsError::Io => "the system refused to read or save the settings.",
        })
    }
}

impl std::error::Error for SettingsError {}
