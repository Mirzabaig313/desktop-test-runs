//! The limits of a pick's request and reply, one named constant each. `PickOptions::with_types`
//! applies the type limits to a request; the reply decoder in `wire/decode.rs` applies the file,
//! name and type limits to a reply.

/// The largest picked file, 32 MiB (the HTTPS plugin's body cap). A platform half answers
/// code 1 for a larger file (`PickError::TooLarge`), and the reply decoder refuses a reply that
/// carries one anyway, whole and wiped, as `PickError::TooLarge`. Kotlin twin
/// `FilePickerPlugin.MAX_PICKED_FILE_BYTES`.
pub const MAX_PICKED_FILE_BYTES: usize = 33_554_432;

/// The largest message either way: `MAX_PICKED_FILE_BYTES` plus 64 KiB for the name, the type
/// and the framing. Kotlin twin `FilePickerPlugin.MAX_MESSAGE_BYTES`.
///
/// `CHANNEL` sets it as the channel's message limit; a reply over it is `PluginError::TooLarge`,
/// which a pick answers as `PickError::TooLarge`.
pub const MAX_MESSAGE_BYTES: usize = 33_619_968;

/// The most types a pick may offer. Kotlin twin `FilePickerPlugin.MAX_TYPES`.
///
/// `PickOptions::with_types` refuses more as `PickError::BadType`; a platform half answers a
/// request with more code 3.
pub const MAX_TYPES: usize = 8;

/// The longest type, in bytes, in a request or a reply. Kotlin twin
/// `FilePickerPlugin.MAX_TYPE_BYTES`.
///
/// `PickOptions::with_types` refuses a longer type as `PickError::BadType`; the reply decoder
/// refuses a reply with a longer type as `PickError::Unreadable`.
pub const MAX_TYPE_BYTES: usize = 127;

/// The longest file name, in bytes of UTF-8. A platform half cuts a longer display name at a
/// character boundary; the reply decoder refuses a reply with a longer name, whole and wiped, as
/// `PickError::Unreadable`. Kotlin twin `FilePickerPlugin.MAX_FILE_NAME_BYTES`.
pub const MAX_FILE_NAME_BYTES: usize = 1_024;

/// The largest request, in bytes: the version, the types' count, and `MAX_TYPES` types of
/// `MAX_TYPE_BYTES` with their lengths.
pub(crate) const REQUEST_BYTES: usize = 1 + 4 + MAX_TYPES * (4 + MAX_TYPE_BYTES);

/// The largest reply beside the file's bytes: the version, the result, the name and the type at
/// their limits with their lengths, the size field and the bytes' length.
pub(crate) const REPLY_BESIDE_FILE_BYTES: usize =
    1 + 1 + 4 + MAX_FILE_NAME_BYTES + 4 + MAX_TYPE_BYTES + 4 + 4;

// The largest request, and a reply with the largest file, fit the channel's limit.
const _: () = assert!(REQUEST_BYTES <= MAX_MESSAGE_BYTES);
const _: () = assert!(MAX_PICKED_FILE_BYTES + REPLY_BESIDE_FILE_BYTES <= MAX_MESSAGE_BYTES);
// The size field and the lengths go on the wire as `u32`s.
const _: () = assert!(MAX_MESSAGE_BYTES <= u32::MAX as usize);
