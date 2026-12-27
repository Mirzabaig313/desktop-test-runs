//! The two numbers a notification has outside the app, its id and its place, and the tap that
//! brings them back.

use crate::limits::MAX_NOTIFICATIONS;

/// What [`NotificationId::new`] panics with.
const ID_OUT_OF_RANGE: &str = "a notification id is a number from 0 to 23";

/// Which notification: a number from 0 to 23 that means the same in every run of the app.
///
/// It is the notification's name in the system. A [`show`](crate::show) of an id replaces what
/// that id has on screen and what it has scheduled.
///
/// Declare each as a `const`. A number out of range then does not compile:
///
/// ```compile_fail,E0080
/// use framebind_plugin_notifications::NotificationId;
/// const TOO_MANY: NotificationId = NotificationId::new(24);
/// # fn main() { let _ = TOO_MANY; }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NotificationId(u32);

impl NotificationId {
    /// The id `number`, for a `const`. For a number known only at run time use
    /// [`try_new`](Self::try_new).
    ///
    /// # Panics
    ///
    /// When `number` is [`MAX_NOTIFICATIONS`] or more. In a `const` that is a compile error.
    pub const fn new(number: u32) -> NotificationId {
        assert!(number < MAX_NOTIFICATIONS, "{}", ID_OUT_OF_RANGE);
        NotificationId(number)
    }

    /// The id `number`, or `None` when it is [`MAX_NOTIFICATIONS`] or more.
    pub const fn try_new(number: u32) -> Option<NotificationId> {
        if number < MAX_NOTIFICATIONS {
            Some(NotificationId(number))
        } else {
            None
        }
    }

    /// The number, 0 to 23.
    pub const fn number(self) -> u32 {
        self.0
    }
}

/// Where in the app a notification leads: a number the app gives a meaning, one for each screen.
///
/// The system keeps it with the notification and gives it back with the tap. Other programs can
/// read it and, on some systems, make one up. Never use one for a record: the app finds the record
/// itself, after its lock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Place(u32);

impl Place {
    /// 0, the place of a notification that names none.
    pub const NONE: Place = Place(0);

    /// The place `number`. 0 is [`Place::NONE`].
    pub const fn new(number: u32) -> Place {
        Place(number)
    }

    /// The number.
    pub const fn number(self) -> u32 {
        self.0
    }
}

/// The user tapped a notification: which one, and where it leads.
///
/// It is a wish to go somewhere, never a proof that the user did something: on Linux and Windows
/// any program of the same user can make one. It opens no lock and confirms nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Tap {
    /// The notification's id.
    pub id: NotificationId,
    /// Its place; [`Place::NONE`] when it named none. The number can be one the app gives no
    /// meaning: an earlier version of the app can have posted it.
    pub place: Place,
}

impl Tap {
    /// A tap of these two numbers.
    pub const fn new(id: NotificationId, place: Place) -> Tap {
        Tap { id, place }
    }
}
