//! The entry of the `settings_file` fuzz target. Built only with cargo-fuzz's `--cfg fuzzing`.

use crate::SettingsError;
use crate::format::{Entries, MAX_SETTINGS, MAX_SETTINGS_FILE_BYTES};

/// Decodes `bytes` and checks that an accepted file is within the limits and encodes to the same
/// bytes.
pub fn settings_file(bytes: &[u8]) {
    let entries = match Entries::decode(bytes) {
        Ok(entries) => entries,
        Err(error) => {
            // Written out here, so a wrong constant in the reader is caught.
            let later = bytes.starts_with(b"FBS") && bytes.get(3).is_some_and(|v| *v > 1);
            let expected = match later {
                true => SettingsError::UnknownVersion,
                false => SettingsError::Corrupt,
            };
            assert_eq!(error, expected);
            return;
        }
    };
    assert!(bytes.len() <= MAX_SETTINGS_FILE_BYTES);
    assert!(entries.len() <= MAX_SETTINGS);
    assert_eq!(entries.encode(), bytes);
}
