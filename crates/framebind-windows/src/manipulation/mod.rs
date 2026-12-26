//! A precision touchpad's two-finger scroll through DirectManipulation, as the app's scroll
//! phases.
//!
//! Each window has one DirectManipulation viewport in manual-update mode (`win32`). When Windows
//! asks the window whether a touchpad's contact is its (`DM_POINTERHITTEST`), the window puts the
//! viewport back at the content's centre, hands it the contact, and from then on pumps the
//! viewport's `Update` on each vsync tick while a manipulation runs: never at rest. The event
//! handler (`handler`) only keeps the newest transform it is told; after each `Update` the window
//! reads it, and the viewport's status from `GetStatus`, which is the truth for whether a
//! manipulation runs ([`ManipulationNews`]). It tells its client the scroll phases
//! [`Manipulation`] makes of them:
//!
//! - the status `RUNNING` begins a scroll, whose `Begin` waits for the first move, as core asks;
//! - each move of the content's transform is an `Update` of that many px, measured from the
//!   centre the viewport was put at, so the first move is told too;
//! - any other status after `RUNNING` is the `End`, with the velocity of the last
//!   [`VELOCITY_WINDOW_NS`] of moves; core's `Decay` fling runs from it.
//!
//! At each contact that finds no manipulation running, and after each `End`, the viewport goes back
//! to the centre with one `Update` whose news is thrown away; the centre's transform read at the
//! contact is where the next manipulation starts from, and a transform read while none runs is
//! where the content is: the jump is never told as a move. DirectManipulation's own inertia is off: the app's fling is the same on every
//! desktop.
//!
//! Everything DirectManipulation hands over is hostile input: a status that is none of Microsoft's
//! is no running one, and a transform that is not finite or past the content's size is refused.

use framebind_core::{ScrollInput, ScrollInputPhase};
use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;

use crate::window::input::{InputReads, Readings};

use velocity::Velocity;

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the event handler's COM object")]
pub(crate) mod handler;
pub(crate) mod velocity;
#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "DirectManipulation's calls")]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// Windows asks whether a pointer's contact is the window's to manipulate; `wparam`'s low word is
/// the pointer's id (`winuser.h`).
pub(crate) const DM_POINTERHITTEST: u32 = 0x0250;

/// A precision touchpad's pointer type (`POINTER_INPUT_TYPE`, `winuser.h`).
pub(crate) const PT_TOUCHPAD: i32 = 5;

/// The time of moves the release velocity is measured over: 100 ms.
pub(crate) const VELOCITY_WINDOW_NS: i64 = 100_000_000;

/// How long the pump runs after a contact, or after the last tick a manipulation ran, while none
/// runs: 2 s. Fingers that rest longer and then move are not followed.
pub(crate) const MAX_IDLE_PUMP_NS: i64 = 2_000_000_000;

/// The side of the content the viewport pans over, in px: 2^15, so a translation keeps 1/256 px
/// in an `f32`. The viewport starts at its centre and goes back there at each contact and each
/// end, so one gesture moves up to half of it in any direction.
pub(crate) const CONTENT_SIDE_PX: i32 = 1 << 15;

/// `E_FAIL`, the answer of a handler method that panicked.
const E_FAIL_CODE: i32 = 0x8000_4005_u32.cast_signed();

/// The entry name of a panic in the handler: `panic=direct_manipulation`.
const HANDLER_ENTRY: &str = "direct_manipulation";

/// A viewport's status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Status {
    /// `DIRECTMANIPULATION_RUNNING`.
    Running,
    /// `DIRECTMANIPULATION_READY`, or any other: no manipulation runs.
    #[default]
    Idle,
}

impl Status {
    /// `DIRECTMANIPULATION_STATUS`'s value (`RUNNING` is 3); any other number is idle.
    pub(crate) const fn of(value: i32) -> Status {
        if value == 3 {
            Status::Running
        } else {
            Status::Idle
        }
    }
}

/// What one `Update` brought: the newest status and the newest transform, each in its own slot,
/// so nothing that matters is dropped (a transform is where the content is, not a move).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ManipulationNews {
    /// The viewport's status, `None` when none was read.
    pub(crate) status: Option<Status>,
    /// The content's translation in px, `None` when it did not change.
    pub(crate) transform: Option<(f32, f32)>,
}

/// What a window asks of its DirectManipulation viewport. Every call is on the window's thread.
pub(crate) trait ManipulationPort {
    /// Hands the touchpad's contact `pointer_id` to the viewport (`SetContact`); false when it is
    /// refused or there is no viewport.
    fn contact(&self, pointer_id: u32) -> bool;
    /// Runs the viewport's `Update`, and gives its news: the handler's newest transform and the
    /// status `GetStatus` reads after it.
    fn update(&self) -> ManipulationNews;
    /// Puts the viewport back at the content's centre, runs one `Update` whose news is thrown
    /// away, and gives the content's transform there; `None` with no viewport.
    fn reset(&self) -> Option<(f32, f32)>;
    /// Disables the viewport, removes its handler and deactivates the manager, before the window
    /// is destroyed. Once.
    fn end(&self);
}

/// No viewport: no contact is taken.
pub(crate) struct NoManipulation;

impl ManipulationPort for NoManipulation {
    fn contact(&self, _pointer_id: u32) -> bool {
        false
    }

    fn update(&self) -> ManipulationNews {
        ManipulationNews::default()
    }

    fn reset(&self) -> Option<(f32, f32)> {
        None
    }

    fn end(&self) {}
}

/// The scroll inputs one `Update` makes: at most three, a `Begin`, its first `Update` and an
/// `End`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Scrolls {
    kept: [Option<ScrollInput>; 3],
}

impl Scrolls {
    fn push(&mut self, scroll: ScrollInput) {
        if let Some(place) = self.kept.iter_mut().find(|place| place.is_none()) {
            *place = Some(scroll);
        }
    }

    /// Each, in order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = ScrollInput> + '_ {
        self.kept.iter().flatten().copied()
    }
}

/// Where the window's manipulation is (module docs). Plain values, so it is copied in and out of
/// the window's state with no borrow held.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Manipulation {
    /// Where the contact was, in client px: the scroll's place.
    at: (f32, f32),
    /// The status last read.
    status: Status,
    /// Where the content is: the transform last read, or the centre after a reset.
    last: Option<(f32, f32)>,
    /// Whether the app was told the `Begin`.
    begun: bool,
    /// Whether the pump runs.
    pumping: bool,
    /// The contact's time, or the last tick's while a manipulation ran.
    busy_ns: i64,
    velocity: Velocity,
}

impl Manipulation {
    /// No manipulation, no pump.
    pub(crate) fn new() -> Manipulation {
        Manipulation::default()
    }

    /// Whether a manipulation runs, as the last `Update` read.
    pub(crate) fn is_running(&self) -> bool {
        self.status == Status::Running
    }

    /// A touchpad's contact at `at` in client px went to the viewport at `now_ns`, put at the
    /// content's centre, whose transform is `centre`: the pump starts.
    pub(crate) fn contact(&mut self, at: (f32, f32), now_ns: i64, centre: Option<(f32, f32)>) {
        if at.0.is_finite() && at.1.is_finite() {
            self.at = at;
        }
        self.rebase(centre);
        self.pumping = true;
        self.busy_ns = now_ns;
    }

    /// The viewport is at the centre `centre` now: where the next move is measured from.
    fn rebase(&mut self, centre: Option<(f32, f32)>) {
        if let Some((x_px, y_px)) =
            centre.filter(|&(x_px, y_px)| is_in_range(x_px) && is_in_range(y_px))
        {
            self.last = Some((x_px, y_px));
        }
    }

    /// Whether the window pumps the viewport on the next tick.
    pub(crate) fn is_pumping(&self) -> bool {
        self.pumping
    }

    /// One `Update`'s news at `now_ns`, as the scroll inputs it makes. A run that starts is told
    /// before its move, a run that ends after its last move.
    pub(crate) fn step(&mut self, news: ManipulationNews, now_ns: i64) -> Scrolls {
        let mut scrolls = Scrolls::default();
        let starts = news.status == Some(Status::Running);
        if starts {
            self.status_read(Status::Running, now_ns, &mut scrolls);
        }
        if let Some((x_px, y_px)) = news.transform {
            self.moved(x_px, y_px, now_ns, &mut scrolls);
        }
        if let Some(status) = news.status.filter(|_| !starts) {
            self.status_read(status, now_ns, &mut scrolls);
        }
        scrolls
    }

    /// After a tick's news at `now_ns`: whether the pump asks for another tick. It does while a
    /// manipulation runs, and for [`MAX_IDLE_PUMP_NS`] after a contact or the last tick one ran.
    pub(crate) fn tick_done(&mut self, now_ns: i64) -> bool {
        if !self.pumping {
            return false;
        }
        if self.is_running() {
            self.busy_ns = now_ns;
        } else {
            self.pumping = now_ns.saturating_sub(self.busy_ns) < MAX_IDLE_PUMP_NS;
        }
        self.pumping
    }

    fn status_read(&mut self, status: Status, now_ns: i64, scrolls: &mut Scrolls) {
        let was = std::mem::replace(&mut self.status, status);
        match (was, status) {
            (Status::Idle, Status::Running) => {
                self.begun = false;
                self.velocity = Velocity::default();
            }
            (Status::Running, Status::Idle) => {
                if std::mem::take(&mut self.begun) {
                    let velocity = self.velocity.at(now_ns);
                    let end = ScrollInputPhase::End { velocity };
                    scrolls.push(self.scroll(0.0, 0.0, now_ns, end));
                }
                self.pumping = false;
            }
            _ => {}
        }
    }

    /// The transform is (`x_px`, `y_px`) now. While a manipulation runs, its change is a move;
    /// otherwise it is where the content is. A refused one is not kept.
    fn moved(&mut self, x_px: f32, y_px: f32, now_ns: i64, scrolls: &mut Scrolls) {
        if !is_in_range(x_px) || !is_in_range(y_px) {
            return;
        }
        let Some((last_x, last_y)) = self.last.replace((x_px, y_px)) else {
            return;
        };
        let (dx_px, dy_px) = (x_px - last_x, y_px - last_y);
        if !self.is_running() || (dx_px == 0.0 && dy_px == 0.0) {
            return;
        }
        if !self.begun {
            self.begun = true;
            scrolls.push(self.scroll(dx_px, dy_px, now_ns, ScrollInputPhase::Begin));
        }
        self.velocity.add(now_ns, dx_px, dy_px);
        scrolls.push(self.scroll(dx_px, dy_px, now_ns, ScrollInputPhase::Update));
    }

    fn scroll(&self, dx_px: f32, dy_px: f32, now_ns: i64, phase: ScrollInputPhase) -> ScrollInput {
        ScrollInput::new(self.at.0, self.at.1, dx_px, dy_px, now_ns, phase)
    }
}

/// Whether a translation is one the content can have: finite, and within its side.
fn is_in_range(px: f32) -> bool {
    px.is_finite() && px.abs() <= CONTENT_SIDE_PX as f32
}

/// The place in client px of the contact a `DM_POINTERHITTEST` with `wparam` names, and its id: a
/// touchpad's only, read from Windows' record of the pointer, never from the message. `None` for
/// any other pointer and one Windows refuses to read.
pub(crate) fn touchpad_contact(
    wparam: usize,
    reads: &impl InputReads,
) -> Option<(u32, (f32, f32))> {
    let id = (wparam & 0xFFFF) as u16;
    let mut readings = Readings::new();
    reads.pointer_readings(id, false, &mut readings);
    let newest = *readings.as_slice().last()?;
    if newest.pointer_type != PT_TOUCHPAD {
        return None;
    }
    let at = newest.at.in_client(reads.client_origin()?);
    Some((u32::from(id), at))
}

/// Runs one handler method's `body` inside the boundary guard: a panic logs
/// `panic=direct_manipulation` to `errors` and answers `E_FAIL`.
pub(crate) fn guarded(errors: &Log, body: impl FnOnce() -> i32) -> i32 {
    guard_callback(&**errors, HANDLER_ENTRY, E_FAIL_CODE, body)
}
