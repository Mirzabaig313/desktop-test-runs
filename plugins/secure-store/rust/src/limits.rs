//! The limits of the store, one named constant each.

/// The longest name of a secret, in bytes. A longer one is `SecureStoreError::BadName`, and nothing
/// is sent.
pub const MAX_NAME_BYTES: usize = 64;

/// The largest secret, 16 KiB. A larger one is `SecureStoreError::TooLarge`, and nothing is sent. A
/// reply that carries one is refused whole and wiped.
pub const MAX_SECRET_BYTES: usize = 16_384;

/// The most secrets that one app keeps. A put of a new name past it is `SecureStoreError::Full`; a
/// put of a name that is there already replaces its secret.
pub const MAX_SECRETS: usize = 256;

/// The largest message, in both directions. The largest valid one, a put with the longest name and
/// the largest secret, has 16,458 bytes.
pub const MAX_MESSAGE_BYTES: usize = 16_512;

/// How long a call waits for its answer, in milliseconds; then it is `SecureStoreError::TimedOut`.
/// `SecureStore::unlock` alone has no deadline, since it waits for the user.
pub const CALL_DEADLINE_MS: u32 = 10_000;

/// How many calls of a [`SecretKeeper`](crate::platform::SecretKeeper) run at once beside `unlock`,
/// each on a thread `framebind-store-work` that ends with it, for all the engines over one type of
/// keeper in the process. A call behind one that nobody waits for any more is
/// [`ErrorCode::Busy`](crate::platform::ErrorCode::Busy).
pub const MAX_WORK_THREADS: usize = 1;

/// How many `unlock`s of a [`SecretKeeper`](crate::platform::SecretKeeper) run at once, on a thread
/// `framebind-store-unlock` that ends with it. A second one is
/// [`ErrorCode::Busy`](crate::platform::ErrorCode::Busy).
pub const MAX_UNLOCK_THREADS: usize = 1;

/// The largest put: the version, the switches, the longest name and the largest secret, each of the
/// two behind its length.
pub(crate) const LARGEST_PUT_BYTES: usize = 1 + 1 + 4 + MAX_NAME_BYTES + 4 + MAX_SECRET_BYTES;

const _: () = assert!(LARGEST_PUT_BYTES <= MAX_MESSAGE_BYTES);
