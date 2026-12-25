//! What a live update reports about itself and about the phone: its state, what Android does
//! about promotion, why a live update was refused, and what the app may do.

/// Where a live update stands. Read it with [`LiveUpdate::state`](crate::LiveUpdate::state).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LiveState {
    /// The first show is on its way to Android and has not been answered.
    Starting,
    /// Android showed the live update, as a promoted notification or a plain one.
    Shown {
        /// What Android reported about promotion when it answered the latest show.
        promotion: Promotion,
    },
    /// Android or the plugin refused to show it. It takes no more updates; its slot stays taken
    /// until its handle is ended or dropped.
    Refused(Refusal),
    /// The notification is gone from the shade although the app did not end it: the user
    /// dismissed it, or it was removed after its `stale_after_ms`. The two cannot be told apart. It
    /// takes no more updates.
    Removed,
    /// The app ended it, with [`LiveUpdate::end`](crate::LiveUpdate::end) or
    /// [`end_all`](crate::end_all). It takes no more updates.
    Ended,
}

/// What the platform reports about promotion, a live update's place in the system's own status
/// surfaces. It says nothing about a phone maker's island: no Android call says whether an island
/// drew the live update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Promotion {
    /// A posted copy of the notification carries Android's promoted flag. The flag is set after
    /// the post, so the first show's answer is at most [`Requested`](Promotion::Requested); each
    /// later answer says what the previous post got.
    Promoted,
    /// The notification asked for promotion and has the promotable form, and no posted copy has
    /// shown the flag.
    Requested,
    /// The user turned Live Updates off for the app.
    NotAllowed,
    /// Android 15 or older, or a platform with nothing to promote a live update to.
    Unsupported,
}

/// Whether the platform promotes a live update that asks for it. The `promotion` of an
/// [`Access`]. A live update's own state is [`Promotion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PromotionAccess {
    /// The platform promotes a live update that asks.
    Allowed,
    /// The user turned Live Updates off for the app.
    NotAllowed,
    /// Android 15 or older, or a platform with nothing to promote a live update to.
    Unsupported,
}

/// Why a live update was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// The app has no permission to post notifications, or its notifications are off.
    NotificationsOff,
    /// The user turned off the plugin's notification channel.
    ChannelOff,
    /// There is no platform half, the host is gone, the platform has no live statuses, or the
    /// platform half does not know the method.
    Unavailable,
    /// A message was broken on either side, or the platform half failed, or a full queue refused a
    /// show more than `MAX_BUSY_RETRIES` times in a row.
    Failed,
}

/// What the phone allows. A reply of [`access`](crate::access) and
/// [`request_notifications`](crate::request_notifications).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Access {
    /// Whether the app may post notifications. A refused `POST_NOTIFICATIONS` permission is
    /// `false` here, never an error.
    pub notifications: bool,
    /// Whether the platform promotes a live update that asks for it.
    pub promotion: PromotionAccess,
    /// Android's API level (`Build.VERSION.SDK_INT`); 0 on other platforms.
    pub platform_level: u32,
}

impl Access {
    /// What a platform allows, for a platform half written in Rust
    /// ([`LiveSurface::access`](crate::platform::LiveSurface::access)).
    pub const fn new(
        notifications: bool,
        promotion: PromotionAccess,
        platform_level: u32,
    ) -> Access {
        Access {
            notifications,
            promotion,
            platform_level,
        }
    }
}
