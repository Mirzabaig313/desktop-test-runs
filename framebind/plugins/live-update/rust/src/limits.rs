//! The limits of a live update's content and messages, one named constant each. The content rules
//! in `validate.rs` apply the limits on text, journeys, countdowns and stale-after times.

/// The most live updates an app has running at once. Android keeps at most 50 posted
/// notifications for a package, so this leaves room. A `start` past it is
/// `LiveUpdateError::TooManyLiveUpdates`.
/// The Kotlin twin is `LiveContentModel.MAX_LIVE_UPDATES` in `plugins/live-update/android`.
pub const MAX_LIVE_UPDATES: usize = 4;

/// The longest title, public title and channel name, in UTF-8 bytes: one line of a card.
/// The Kotlin twin is `LiveContentModel.MAX_TITLE_BYTES` in `plugins/live-update/android`.
pub const MAX_TITLE_BYTES: usize = 96;

/// The longest body text, in UTF-8 bytes: two lines.
/// The Kotlin twin is `LiveContentModel.MAX_TEXT_BYTES` in `plugins/live-update/android`.
pub const MAX_TEXT_BYTES: usize = 192;

/// The longest chip text, in UTF-8 bytes. The status chip shows about 7 characters and a
/// character takes up to 4 bytes.
/// The Kotlin twin is `LiveContentModel.MAX_CHIP_TEXT_BYTES` in `plugins/live-update/android`.
pub const MAX_CHIP_TEXT_BYTES: usize = 28;

/// The most segments in a journey. Android draws at most 10 and merges any more into one.
/// The Kotlin twin is `LiveContentModel.MAX_SEGMENTS` in `plugins/live-update/android`.
pub const MAX_SEGMENTS: usize = 10;

/// The most points in a journey. Android draws at most 4.
/// The Kotlin twin is `LiveContentModel.MAX_POINTS` in `plugins/live-update/android`.
pub const MAX_POINTS: usize = 4;

/// The largest progress maximum: the sum of a journey's segment lengths, or a determinate
/// `max`. Android takes an `int`, so this is `i32::MAX`.
/// The Kotlin twin is `LiveContentModel.MAX_PROGRESS` in `plugins/live-update/android`.
pub const MAX_PROGRESS: u32 = 2_147_483_647;

/// The shortest `stale_after_ms`, in ms: a minute.
/// The Kotlin twin is `LiveContentModel.MIN_STALE_AFTER_MS` in `plugins/live-update/android`.
pub const MIN_STALE_AFTER_MS: u32 = 60_000;

/// The longest `stale_after_ms`, in ms: a day.
/// The Kotlin twin is `LiveContentModel.MAX_STALE_AFTER_MS` in `plugins/live-update/android`.
pub const MAX_STALE_AFTER_MS: u32 = 86_400_000;

/// The `stale_after_ms` of `LiveContent::default()`, in ms: two minutes.
/// The Kotlin twin is `LiveContentModel.DEFAULT_STALE_AFTER_MS` in `plugins/live-update/android`.
pub const DEFAULT_STALE_AFTER_MS: u32 = 120_000;

/// The longest `countdown_ms`, in ms: a day.
/// The Kotlin twin is `LiveContentModel.MAX_COUNTDOWN_MS` in `plugins/live-update/android`.
pub const MAX_COUNTDOWN_MS: u32 = 86_400_000;

/// The shortest time between two shows of one live update that reach Android, in ms. Four live
/// updates at this rate stay under the system's limit of 5 updates a second for a package. The
/// crate sends the next show of a live update when the answer to the last arrives, and relies on
/// the platform half to answer this long after it posts a show: the Kotlin half, or
/// [`platform::LiveUpdateEngine`](crate::platform::LiveUpdateEngine) for a half written in Rust.
/// The Kotlin twin is `LiveContentModel.MIN_UPDATE_INTERVAL_MS` in `plugins/live-update/android`.
pub const MIN_UPDATE_INTERVAL_MS: u32 = 1_000;

/// How many times in a row a show or an end that a full queue answered `Busy` is sent again at the
/// next delivery. A show is then refused as failed. An end is then owed: it is sent again when the
/// plugin next runs, and after waits of a second to a minute, until the platform half takes it.
/// The Kotlin half has no twin: only this crate retries a send.
pub const MAX_BUSY_RETRIES: u32 = 3;

/// The first wait before an end is sent again that a full queue refused, and before a platform half
/// written in Rust makes a failed removal again, in ms. Each later wait is twice as long.
/// The Kotlin half has no twin.
pub(crate) const FIRST_END_RETRY_MS: u32 = 1_000;

/// The longest such wait, in ms. The tries go on at this pace until one succeeds.
/// The Kotlin half has no twin.
pub(crate) const MAX_END_RETRY_MS: u32 = 60_000;

/// How much longer than its countdown a live update with one stays when no update follows, in ms,
/// where a platform half written in Rust removes it.
/// The Kotlin twin is `LiveContentModel.COUNTDOWN_GRACE_MS` in `plugins/live-update/android`.
pub(crate) const COUNTDOWN_GRACE_MS: u32 = 60_000;

/// The largest message on the plugin's channel, in bytes, in both directions. The largest valid
/// show is under 700 bytes (a test encodes it). `CHANNEL` sets it as the channel's message limit.
/// The Kotlin twin is `LiveContentModel.MAX_MESSAGE_BYTES` in `plugins/live-update/android`.
pub const MAX_MESSAGE_BYTES: usize = 1_024;
