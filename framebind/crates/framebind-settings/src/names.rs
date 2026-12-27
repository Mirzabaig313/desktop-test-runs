//! The rule for a setting's key and for the name of a settings file.

/// The longest key of a setting, and the longest name of a settings file, in bytes. A longer one
/// is refused: [`SettingsError::BadKey`](crate::SettingsError::BadKey) or
/// [`SettingsError::BadName`](crate::SettingsError::BadName).
pub const MAX_SETTING_KEY_BYTES: usize = 64;

/// Whether `key` is 1 to [`MAX_SETTING_KEY_BYTES`] bytes of `a-z0-9._-` and starts with no dot.
pub(crate) fn is_key(key: &str) -> bool {
    (1..=MAX_SETTING_KEY_BYTES).contains(&key.len())
        && !key.starts_with('.')
        && key
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
}

/// Whether `name` can name a settings file on every platform: the rule of [`is_key`], and not a
/// name that Windows keeps for a device. Windows keeps those with an ending too, so
/// `nul.settings` is the device `nul`.
pub(crate) fn is_file_name(name: &str) -> bool {
    is_key(name) && !is_device(name.split('.').next().unwrap_or(name))
}

/// Whether Windows keeps the lower-case `name` for a device.
fn is_device(name: &str) -> bool {
    matches!(name, "con" | "prn" | "aux" | "nul")
        || name
            .strip_prefix("com")
            .or_else(|| name.strip_prefix("lpt"))
            .is_some_and(|port| port.len() == 1 && port.as_bytes()[0].is_ascii_digit())
}
