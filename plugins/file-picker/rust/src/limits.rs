//! The limits of a pick's request and reply. The Kotlin half has the same constants.

/// The largest picked file, 32 MiB. A larger one is
/// [`PickError::TooLarge`](crate::PickError::TooLarge).
pub const MAX_PICKED_FILE_BYTES: usize = 33_554_432;

/// The largest message either way: [`MAX_PICKED_FILE_BYTES`] plus 64 KiB for the name, the type and
/// the framing.
pub const MAX_MESSAGE_BYTES: usize = 33_619_968;

/// The most types a pick may offer. [`PickOptions::with_types`](crate::PickOptions::with_types)
/// refuses more.
pub const MAX_TYPES: usize = 8;

/// The longest type, in bytes, in a request or a reply.
pub const MAX_TYPE_BYTES: usize = 127;

/// The longest file name, in bytes of UTF-8. A platform half cuts a longer display name at a
/// character boundary.
pub const MAX_FILE_NAME_BYTES: usize = 1_024;

/// The version, the types' count, and [`MAX_TYPES`] types with their lengths.
pub(crate) const REQUEST_BYTES: usize = 1 + 4 + MAX_TYPES * (4 + MAX_TYPE_BYTES);

/// The version, the result, the name and the type with their lengths, the size field and the bytes'
/// length.
pub(crate) const REPLY_BESIDE_FILE_BYTES: usize =
    1 + 1 + 4 + MAX_FILE_NAME_BYTES + 4 + MAX_TYPE_BYTES + 4 + 4;

// The largest request, and a reply with the largest file, fit the channel's limit.
const _: () = assert!(REQUEST_BYTES <= MAX_MESSAGE_BYTES);
const _: () = assert!(MAX_PICKED_FILE_BYTES + REPLY_BESIDE_FILE_BYTES <= MAX_MESSAGE_BYTES);
// The size field and the lengths are `u32`s in a message.
const _: () = assert!(MAX_MESSAGE_BYTES <= u32::MAX as usize);
