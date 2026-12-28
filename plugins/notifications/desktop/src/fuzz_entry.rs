//! The entries for the `toast_launch` and `app_call` fuzz targets in `fuzz/`: thin functions that take
//! bytes and run the crate-private readers of what any program of the user can send as a tap. The
//! module exists only when cargo-fuzz builds with `--cfg fuzzing`, so the stable build never sees it.

#[cfg(target_os = "linux")]
pub use crate::taps::fuzz_entry::app_call;
use crate::toast_rules::launch::{launch_text, read_launch};

/// Reads `bytes`, two for each UTF-16 unit, as the launch text of a toast on Windows.
/// `fuzz/seed-bus-messages.sh` writes the seeds.
///
/// A text that is read is the one that a toast of that id and place has, unit for unit.
pub fn toast_launch(bytes: &[u8]) {
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    if let Some((id, place)) = read_launch(&units) {
        assert!(id.number() < framebind_plugin_notifications::MAX_NOTIFICATIONS);
        assert!(launch_text(id, place).encode_utf16().eq(units));
    }
}
