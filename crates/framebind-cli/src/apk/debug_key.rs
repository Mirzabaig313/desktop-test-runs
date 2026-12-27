//! Whether a release APK is signed with the debug key the Android build tools make on each machine. Its
//! password is public (`android`), so whoever gets the key file can sign an update that a phone takes
//! for the app's own, and the app cannot change its key without a reinstall by every user.
//!
//! The certificate of the key names its owner `Android Debug`. An APK for API 30 and later has its
//! certificate uncompressed in the signing block, so the APK's bytes are searched for that name as a
//! certificate writes it, and no tool runs.

use std::path::Path;

use crate::binary::{BinaryError, BinaryFile, any_piece};
use crate::system::System;

/// The owner's name of the debug certificate, with its length before it.
const DEBUG_OWNER: &[u8] = b"\x0dAndroid Debug";

/// What a certificate writes before an owner's name: the identifier of a common name, then the kind of
/// text, UTF-8 or printable.
const COMMON_NAMES: [&[u8]; 2] = [b"\x06\x03\x55\x04\x03\x0c", b"\x06\x03\x55\x04\x03\x13"];

/// The warning of `framebind build release`.
pub(super) const WARNING: &str = "warning: this release is signed with Android's debug key, whose \
    password is public. Give it to nobody: anyone who gets your debug key file can sign an update \
    that a phone installs over it, and you cannot change the key later. Set your own signingConfig \
    for release in the app module's build.gradle.kts\n";

/// Whether the APK at `apk` holds a certificate of a debug key.
pub(super) fn signed_with(system: &dyn System, apk: &Path) -> Result<bool, BinaryError> {
    let texts = COMMON_NAMES.map(|name| [name, DEBUG_OWNER].concat());
    let longest = texts.iter().map(Vec::len).max().unwrap_or(0);
    let file = BinaryFile::open(system, apk)?;
    any_piece(&file, longest, &|bytes, _| {
        texts.iter().any(|text| {
            bytes
                .windows(text.len())
                .any(|window| window == text.as_slice())
        })
    })
}
