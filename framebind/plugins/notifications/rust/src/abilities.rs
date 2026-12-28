/// What the system can do with a notification, as [`abilities`](crate::abilities) answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Abilities {
    /// [`LockScreen::Hidden`](crate::LockScreen::Hidden) keeps a notification off a locked screen.
    /// Where this is false such a notification has its title and nothing more.
    pub hides_on_lock_screen: bool,
    /// A scheduled notification shows at its time also when the app is closed. Where this is false
    /// [`schedule`](crate::schedule) can answer
    /// [`NotOnThisSystem`](crate::NotificationError::NotOnThisSystem).
    pub schedules_while_closed: bool,
    /// A tap reaches [`on_tap`](crate::on_tap). Where this is false a tap can open the app, but the
    /// app is not told which notification it was.
    pub tells_place_of_tap: bool,
    /// A show that the user's settings suppress answers
    /// [`NotificationsOff`](crate::NotificationError::NotificationsOff) or
    /// [`ChannelOff`](crate::NotificationError::ChannelOff). Where this is false it answers `Ok`.
    pub reports_when_off: bool,
    /// The system has a dialog that asks the user, which [`request_access`](crate::request_access)
    /// can open.
    pub asks_permission: bool,
}

impl Abilities {
    /// Nothing. A platform half sets the fields that hold.
    pub const fn none() -> Abilities {
        Abilities {
            hides_on_lock_screen: false,
            schedules_while_closed: false,
            tells_place_of_tap: false,
            reports_when_off: false,
            asks_permission: false,
        }
    }
}
