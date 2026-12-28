/// How many ids there are, for shown and scheduled notifications together. The set is fixed, so
/// [`clear`](crate::clear) reaches what an earlier run left on a system that gives no list.
pub const MAX_NOTIFICATIONS: u32 = 24;

/// The longest title, public title and channel name, in UTF-8 bytes.
pub const MAX_TITLE_BYTES: usize = 96;

/// The longest text, in UTF-8 bytes.
pub const MAX_TEXT_BYTES: usize = 192;

/// The most channels one run of an app uses, [`NotificationChannel::DEFAULT`] always counted. One
/// more answers [`NotificationError::TooManyChannels`](crate::NotificationError::TooManyChannels).
///
/// [`NotificationChannel::DEFAULT`]: crate::NotificationChannel::DEFAULT
pub const MAX_CHANNELS: usize = 8;

/// The longest channel id, in bytes.
pub const MAX_CHANNEL_ID_BYTES: usize = 32;

/// How long after a post the platform half answers a show, in ms, and so the shortest time between
/// two shows of an app. Android takes 5 posts a second from an app. The Android half spaces shows,
/// scheduled notifications and the posts of the Live Updates plugin together, so beside those a
/// show can wait up to 1.5 s before its post.
pub const MIN_SHOW_INTERVAL_MS: u32 = 1_250;

/// The most shows that wait for the one on its way. One more answers
/// [`NotificationError::Busy`](crate::NotificationError::Busy).
pub const MAX_WAITING_SHOWS: usize = 8;

/// The longest delay of a schedule, in ms: 30 days. A longer one, and 0, answers
/// [`NotificationError::DelayOutOfRange`](crate::NotificationError::DelayOutOfRange).
pub const MAX_SCHEDULE_AHEAD_MS: u32 = 2_592_000_000;

/// The largest message in both directions, in bytes. The largest valid request is under 600 bytes.
pub const MAX_MESSAGE_BYTES: usize = 1_024;

/// The first wait before a `clear` that a full queue refused is sent again, and before a half
/// written in Rust repeats a removal that failed. Each later wait is twice as long.
pub(crate) const FIRST_CLEAR_RETRY_MS: u32 = 1_000;

/// The longest such wait.
pub(crate) const MAX_CLEAR_RETRY_MS: u32 = 60_000;

/// The time between a removal that a system only took as a request
/// ([`Removal::Asked`](crate::platform::Removal::Asked)) and the second one: a post that the first
/// overtook has arrived by then.
pub(crate) const SECOND_REMOVAL_MS: u32 = 1_000;

/// The longest the engine of a half written in Rust waits for one method of its
/// [`NoticeSurface`](crate::platform::NoticeSurface), in ms. It guards against one that hangs: a
/// surface should have a shorter bound of its own. After it the call has failed, and its thread is
/// left behind.
pub const MAX_SURFACE_CALL_MS: u32 = 5_000;

/// The most methods of a surface that hang at once, each in a thread of its own. With this many no
/// other one is run until one of them returns.
pub(crate) const MAX_HUNG_CALLS: usize = 4;

/// How many of those can hang before only removals are tried, so that posts leave room for a clear.
pub(crate) const MAX_HUNG_BEFORE_POSTS_STOP: usize = 2;

/// How long nothing is posted after the engine gave up on a removal that still hangs: the removal
/// could be carried out after the post and take it away.
pub(crate) const HUNG_REMOVAL_HOLD_MS: u32 = 60_000;

/// The longest the `close` of a half written in Rust waits for a removal that it owes, in ms. The
/// host waits 500 ms for all the halves of an app together.
pub const MAX_CLOSE_REMOVAL_MS: u32 = 250;
