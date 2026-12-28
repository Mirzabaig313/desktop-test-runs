//! The limits of the store.

/// The longest name of a secret, in bytes. A longer one is `SecureStoreError::BadName`.
pub const MAX_NAME_BYTES: usize = 64;

/// The largest secret, 16 KiB. A larger one is `SecureStoreError::TooLarge`.
pub const MAX_SECRET_BYTES: usize = 16_384;

/// The most secrets that one app keeps. A put of a new name past it is `SecureStoreError::Full`; an
/// old name can still be replaced.
pub const MAX_SECRETS: usize = 256;

/// The largest message in both directions, in bytes. The largest valid one, a put with the longest
/// name and the largest secret, has 16,458.
pub const MAX_MESSAGE_BYTES: usize = 16_512;

/// How long a call waits for its answer, in milliseconds. Then it is `SecureStoreError::TimedOut`.
/// `SecureStore::unlock` has no deadline, since it waits for the user.
pub const CALL_DEADLINE_MS: u32 = 10_000;

/// How many calls of a [`SecretKeeper`](crate::platform::SecretKeeper) run at once beside `unlock`,
/// for all the engines over one type of keeper in the process. Each runs on a thread
/// `framebind-store-work` that ends with it.
pub const MAX_WORK_THREADS: usize = 1;

/// How many `unlock`s of a [`SecretKeeper`](crate::platform::SecretKeeper) run at once, on a thread
/// `framebind-store-unlock` that ends with it. A second one is
/// [`ErrorCode::Busy`](crate::platform::ErrorCode::Busy).
pub const MAX_UNLOCK_THREADS: usize = 1;

/// The version, the switches, the name and the secret, the last two behind their lengths.
pub(crate) const LARGEST_PUT_BYTES: usize = 1 + 1 + 4 + MAX_NAME_BYTES + 4 + MAX_SECRET_BYTES;

const _: () = assert!(LARGEST_PUT_BYTES <= MAX_MESSAGE_BYTES);
