//! The entry for the `settings_file` fuzz target in `fuzz/`: a thin function that takes bytes and
//! runs the crate-private reader of a settings file. The module exists only when cargo-fuzz builds
//! with `--cfg fuzzing`, so the public-API list and the stable build never see it.

use crate::SettingsError;
use crate::format::{Entries, MAX_SETTINGS, MAX_SETTINGS_FILE_BYTES};

/// Reads `bytes` as a settings file. `fuzz/seed-settings-files.sh` writes the seeds.
///
/// A file that is read is within the caps, and the writer gives the same bytes for its settings.
/// Only a file with the marker and a version above 1 is another version's, and none is too large.
pub fn settings_file(bytes: &[u8]) {
    let entries = match Entries::decode(bytes) {
        Ok(entries) => entries,
        Err(error) => {
            // Checked byte by byte here, not with the reader's own constants.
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
