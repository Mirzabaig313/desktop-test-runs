//! Finds a release APK that is signed with Android's debug key.
//!
//! The key's password is public, so anyone who gets the key file can sign an update that a phone
//! takes for the app's own.
//!
//! The owner in the key's certificate is `Android Debug`. An APK for API 30 and later holds the
//! certificate uncompressed in its signing block, so the file's bytes are searched for that name.

use std::path::Path;

use crate::binary::{BinaryError, BinaryFile, any_piece};
use crate::system::System;

/// The owner's name in DER, after its length.
const DEBUG_OWNER: &[u8] = b"\x0dAndroid Debug";

/// In DER, the identifier of a common name and the string type: UTF-8 or printable.
const COMMON_NAMES: [&[u8]; 2] = [b"\x06\x03\x55\x04\x03\x0c", b"\x06\x03\x55\x04\x03\x13"];

pub(super) const WARNING: &str = "warning: this release is signed with Android's debug key, whose \
    password is public. Give it to nobody: anyone who gets your debug key file can sign an update \
    that a phone installs over it, and you cannot change the key later. Set your own signingConfig \
    for release in the app module's build.gradle.kts\n";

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
