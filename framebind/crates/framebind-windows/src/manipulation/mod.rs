//! Scrolling with a precision touchpad, through DirectManipulation.
//!
//! Each window has one viewport in manual-update mode. After a contact (`DM_POINTERHITTEST`) the
//! window calls its `Update` on each vsync tick, and [`Manipulation`] turns the content's transform
//! into scroll phases. DirectManipulation's inertia is off, since the app has a fling of its own.
//!
//! At each contact and after each scroll the viewport goes back to the content's centre. That jump
//! is not a move, so the news of its `Update` is thrown away.
//!
//! The values are not trusted: an unknown status counts as idle, and a transform that is not finite
//! or lies outside the content is refused.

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

/// `winuser.h`: Windows asks whether the window takes a pointer's contact. The low word of `wparam`
/// is the pointer's id.
pub(crate) const DM_POINTERHITTEST: u32 = 0x0250;

/// `POINTER_INPUT_TYPE` in `winuser.h`.
pub(crate) const PT_TOUCHPAD: i32 = 5;

/// The release velocity is measured over the moves of the last 100 ms.
pub(crate) const VELOCITY_WINDOW_NS: i64 = 100_000_000;

/// How long the window keeps calling `Update` while no manipulation runs. Fingers that rest longer
/// before they move are not followed.
pub(crate) const MAX_IDLE_PUMP_NS: i64 = 2_000_000_000;

/// The side of the content in px. At 2^15 an `f32` still resolves 1/256 px. One scroll can move by
/// half of it, since it starts at the centre.
pub(crate) const CONTENT_SIDE_PX: i32 = 1 << 15;

/// `E_FAIL`.
const E_FAIL_CODE: i32 = 0x8000_4005_u32.cast_signed();

const HANDLER_ENTRY: &str = "direct_manipulation";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Status {
    /// `DIRECTMANIPULATION_RUNNING`.
    Running,
    /// Any other status.
    #[default]
    Idle,
}

impl Status {
    /// `value` is a `DIRECTMANIPULATION_STATUS`.
    pub(crate) const fn of(value: i32) -> Status {
        if value == 3 {
            Status::Running
        } else {
            Status::Idle
        }
    }
}

/// What one `Update` brought. The transform is a position and not a move, so only the newest one is
/// needed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ManipulationNews {
    /// `None` when it was not read.
    pub(crate) status: Option<Status>,
    /// The content's translation in px. `None` when it did not change.
    pub(crate) transform: Option<(f32, f32)>,
}

/// A window's viewport, called on the window's thread only.
pub(crate) trait ManipulationPort {
    /// Hands a touchpad's contact to the viewport. False when Windows refuses it or there is no
    /// viewport.
    fn contact(&self, pointer_id: u32) -> bool;
    fn update(&self) -> ManipulationNews;
    /// Puts the viewport back at the content's centre and gives the transform there.
    fn reset(&self) -> Option<(f32, f32)>;
    /// Called once, before the window is destroyed.
    fn end(&self);
}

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

/// The scroll inputs of one `Update`: at most a `Begin`, an `Update` and an `End`.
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

    pub(crate) fn iter(&self) -> impl Iterator<Item = ScrollInput> + '_ {
        self.kept.iter().flatten().copied()
    }
}

/// The state of a window's scroll. It is `Copy`, so the window can take it out of its state without
/// holding a borrow.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Manipulation {
    /// The contact's place in client px.
    at: (f32, f32),
    status: Status,
    /// The transform read last.
    last: Option<(f32, f32)>,
    /// Whether the app was told the `Begin`. It waits for the first move.
    begun: bool,
    /// Whether the window calls `Update` on each tick.
    pumping: bool,
    /// When the contact came, or the last tick on which a manipulation ran.
    busy_ns: i64,
    velocity: Velocity,
}

impl Manipulation {
    pub(crate) fn new() -> Manipulation {
        Manipulation::default()
    }

    pub(crate) fn is_running(&self) -> bool {
        self.status == Status::Running
    }

    /// The viewport took a contact at `at`, in client px. `centre` is the transform after the
    /// reset.
    pub(crate) fn contact(&mut self, at: (f32, f32), now_ns: i64, centre: Option<(f32, f32)>) {
        if at.0.is_finite() && at.1.is_finite() {
            self.at = at;
        }
        self.rebase(centre);
        self.pumping = true;
        self.busy_ns = now_ns;
    }

    /// Measures the next move from `centre`.
    fn rebase(&mut self, centre: Option<(f32, f32)>) {
        if let Some((x_px, y_px)) =
            centre.filter(|&(x_px, y_px)| is_in_range(x_px) && is_in_range(y_px))
        {
            self.last = Some((x_px, y_px));
        }
    }

    pub(crate) fn is_pumping(&self) -> bool {
        self.pumping
    }

    /// The scroll inputs for the news of one `Update`. A start is handled before the move and an
    /// end after it.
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

    /// Whether the window needs another tick.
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

    /// Records the transform. Its change is a move while a manipulation runs.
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

fn is_in_range(px: f32) -> bool {
    px.is_finite() && px.abs() <= CONTENT_SIDE_PX as f32
}

/// The id and place of the touchpad contact that a `DM_POINTERHITTEST` names. The place comes from
/// Windows' record of the pointer, since any process can post the message. `None` for any other
/// pointer.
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

/// Runs a handler method. A panic is logged and answers `E_FAIL`.
pub(crate) fn guarded(errors: &Log, body: impl FnOnce() -> i32) -> i32 {
    guard_callback(&**errors, HANDLER_ENTRY, E_FAIL_CODE, body)
}
