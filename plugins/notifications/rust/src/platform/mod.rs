//! What a platform half written in Rust needs to serve the channel. An app does not use it.
//!
//! A half implements [`NoticeSurface`] over its system's calls and hands every method of
//! `PlatformHalf` on to a [`NoticeEngine`]. The engine reads each request as hostile input, since
//! any crate of an app can write to the channel, and writes every reply: a surface never sees the
//! wire. A half in another language has to keep the rules below by itself.
//!
//! # What stays on screen
//!
//! Nothing that was posted before a [`clear`](crate::clear) may outlive it, and the app must not
//! have to call again:
//!
//! 1. Every one of the 24 ids owes a removal, whatever this run knows of it.
//! 2. What is scheduled is removed, then what is on screen, and the app has its answer.
//! 3. A second later both are removed once more where the first removal proves too little: the
//!    system was only asked ([`Removal::Asked`]), or this run posted under the id, and that post
//!    can still be on its way.
//! 4. After a failure both are repeated after 1 s, 2 s, 4 s and so on up to a minute, for as long
//!    as the app runs, and at once when a show was taken or a method that hung returned.
//! 5. No later removal reaches a newer notification. A show that is taken replaces what its id had
//!    on screen, so that no longer has to go. A schedule goes out only once its id owes nothing and
//!    the second removal was made. Where the system schedules, a show waits in the same way when
//!    its id was removed within the last second and the system was only asked: a scheduled one
//!    whose time had just come would otherwise land on top of it.
//! 6. A post that was made before the clear and lands after it is removed then.
//!
//! # The close
//!
//! What the app shows stays. What is owed is tried once more: by a clear that failed, that waited
//! in the host's queue or for its turn, or whose second removal was to come. The surface is told
//! first ([`NoticeSurface::close`]), then what is on screen goes, then what is scheduled, then what
//! came on screen meanwhile. The app waits at most 250 ms for it.
//!
//! What fails then stays: the engine stores nothing, and a new run removes nothing by itself. So an
//! app that starts locked calls `clear` at its start.

mod clock;
mod debts;
mod engine;
mod pace;
pub(crate) mod reply;
pub(crate) mod request;
#[cfg(test)]
mod seams;
mod shared;
mod surface;
mod taps;
pub mod testing;
mod work;

pub use crate::limits::{MAX_CLOSE_REMOVAL_MS, MAX_SURFACE_CALL_MS};
pub use crate::posted::{PostedChannel, PostedLockScreen, PostedNotification};
pub use crate::wire::{
    ABILITIES, ACCESS, CLEAR, OPEN_SETTINGS, REMOVE, REQUEST_ACCESS, SCHEDULE, SHOW, TAPPED,
};
pub use engine::NoticeEngine;
pub use surface::{
    LatePost, NoticeSurface, OnAccess, PostAnswer, Removal, SurfaceError, SystemAbilities,
};
pub use taps::TapSink;

#[cfg(test)]
mod tests;
