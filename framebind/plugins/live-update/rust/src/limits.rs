//! The limits of a live update's content and messages. The Kotlin half has those that it needs too
//! under the same names in `LiveContentModel`.

/// The most live updates an app has running at once. Android keeps at most 50 posted notifications
/// for a package, so this leaves room. One more is `LiveUpdateError::TooManyLiveUpdates`.
pub const MAX_LIVE_UPDATES: usize = 4;

/// The longest title, public title and channel name, in UTF-8 bytes.
pub const MAX_TITLE_BYTES: usize = 96;

/// The longest body text, in UTF-8 bytes.
pub const MAX_TEXT_BYTES: usize = 192;

/// The longest chip text, in UTF-8 bytes. The status chip shows about 7 characters, of up to 4
/// bytes each.
pub const MAX_CHIP_TEXT_BYTES: usize = 28;

/// The most segments in a journey. Android draws at most 10 and merges any more into one.
pub const MAX_SEGMENTS: usize = 10;

/// The most points in a journey. Android draws at most 4.
pub const MAX_POINTS: usize = 4;

/// The largest progress maximum: the sum of a journey's segment lengths, or a determinate `max`.
/// Android takes an `int`, so this is `i32::MAX`.
pub const MAX_PROGRESS: u32 = 2_147_483_647;

/// The shortest `stale_after_ms`, in ms: a minute.
pub const MIN_STALE_AFTER_MS: u32 = 60_000;

/// The longest `stale_after_ms`, in ms: a day.
pub const MAX_STALE_AFTER_MS: u32 = 86_400_000;

/// The `stale_after_ms` of `LiveContent::default()`, in ms: two minutes.
pub const DEFAULT_STALE_AFTER_MS: u32 = 120_000;

/// The longest `countdown_ms`, in ms: a day.
pub const MAX_COUNTDOWN_MS: u32 = 86_400_000;

/// The shortest time between two shows of one live update, in ms. Four live updates at this rate
/// stay under Android's limit of 5 updates a second for a package. The platform half keeps it: it
/// answers a show this long after its post, and the next one goes out with the answer.
pub const MIN_UPDATE_INTERVAL_MS: u32 = 1_000;

/// How many times in a row a show or an end that a full queue answered `Busy` is sent again at the
/// next delivery. After that a show is refused as failed, and an end is sent again at growing waits
/// until the platform half takes it.
pub const MAX_BUSY_RETRIES: u32 = 3;

/// The first wait before an end that a full queue refused is sent again, and before a half written
/// in Rust repeats a removal that failed. Each later wait is twice as long.
pub(crate) const FIRST_END_RETRY_MS: u32 = 1_000;

/// The longest such wait.
pub(crate) const MAX_END_RETRY_MS: u32 = 60_000;

/// How much longer than its countdown a live update stays when no update follows, where a half
/// written in Rust removes it.
pub(crate) const COUNTDOWN_GRACE_MS: u32 = 60_000;

/// The largest message in both directions, in bytes. The largest valid show is under 700 bytes.
pub const MAX_MESSAGE_BYTES: usize = 1_024;
