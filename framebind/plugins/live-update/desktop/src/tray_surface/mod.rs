//! The plugin's [`LiveSurface`] on Windows: one icon in the notification area for every live
//! update, and the bar of the taskbar's button.
//!
//! **What is on screen.** The icon's tooltip has the title of the live update that started last,
//! and the bar shows the progress of the last started one that has any. A first show raises a
//! balloon, where the system and the live update's mode allow one.
//!
//! **No title is the first or the last thing that Windows is told of an icon,** since it keeps
//! both. Windows 11 has the first tooltip of a program's icon in the user's registry
//! (`Control Panel\NotifyIconSettings`, `InitialTooltip`), and Explorer keeps the last one of an
//! icon after its program ended and writes it to the registry too (`TrayNotify`, `IconStreams`). So
//! an icon is added with the app's name, gets its title by a change, and has the app's name again,
//! and no balloon, before it is deleted.
//!
//! **An end** puts the title of another live update in the tooltip where one goes on and no balloon
//! was raised. Else it deletes the icon, and adds it again without a balloon for those that go on.
//! A show at `Hidden` after a balloon does the same first. `Removal::Done` means that the shell
//! carried those calls out; that it refused one says nothing, for it can refuse what it could do.
//!
//! **Overlaps.** At the close an `end_all` can run beside a show, an end or an `end_all` that
//! waits for the shell. Each end has a number, and what began before the newest one changes
//! nothing more; what it had asked for by then, it takes down itself. The lock guards the state
//! only, never a call of the shell.

use std::sync::{Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};
use framebind_plugin_live_update::platform::{
    LatePost, LiveSurface, OnAccess, Outcome, PostedContent, PostedLockScreen, Removal, ShowReply,
};
use framebind_plugin_live_update::{Access, MAX_LIVE_UPDATES, Promotion, PromotionAccess};
use zeroize::Zeroizing;

use crate::tray_rules::{Bar, Refusal, balloon_text};

/// How long a show waits, in ms, before it tries once more what the shell refused. A shell can
/// refuse for a moment, as when the computer wakes up.
const REFUSED_WAIT_MS: u32 = 500;

/// A window's handle, as a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window(pub(crate) isize);

/// What the icon is given. A text too long for its field is cut there.
#[derive(Clone, Copy)]
pub(crate) struct Notice<'a> {
    pub(crate) tip: &'a str,
    pub(crate) balloon: Balloon<'a>,
}

/// What a call does to the icon's balloon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Balloon<'a> {
    /// Leaves an earlier one as it is.
    Keep,
    /// Takes it away.
    Empty,
    /// Raises one with this line, which is not empty.
    Raise(&'a str),
}

/// The taskbar's button did not take its bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoButton;

/// The shell of this Windows. Each method may block for as long as the shell does not answer, and
/// is called on a `framebind-plugin` thread or on `framebind-live-pace`.
pub(crate) trait Tray: Send + Sync + 'static {
    /// The app's visible top-level window.
    fn app_window(&self) -> Option<Window>;
    /// Whether `window` is still one of this process.
    fn is_ours(&self, window: Window) -> bool;
    /// The app's name, for a public balloon and a new icon. It holds no data of the user.
    fn app_name(&self) -> Option<String>;
    fn raises_balloons(&self) -> bool;
    /// Adds the icon with `name` as its tooltip, and no balloon.
    fn add_icon(&self, window: Window, name: &str) -> Result<(), Refusal>;
    fn change_icon(&self, window: Window, notice: &Notice<'_>) -> Result<(), Refusal>;
    /// `Ok` when the icon is there.
    fn find_icon(&self, window: Window) -> Result<(), Refusal>;
    /// Waits for `ms` milliseconds.
    fn pause(&self, ms: u32);
    fn delete_icon(&self, window: Window) -> Result<(), Refusal>;
    fn set_bar(&self, window: Window, bar: Bar) -> Result<(), NoButton>;
}

/// A live update as it was shown last.
struct Shown {
    /// Its place among those started.
    started: u64,
    title: Zeroizing<String>,
    bar: Bar,
}

#[derive(Default)]
struct State {
    /// The number of ends so far.
    ends: u64,
    last_started: u64,
    shown: [Option<Shown>; MAX_LIVE_UPDATES],
    /// The slots that raised a balloon since the icon was last deleted.
    raised: [bool; MAX_LIVE_UPDATES],
    /// The window whose icon is up, or may be.
    icon: Option<Window>,
    /// The icon may hold what is over.
    is_stale: bool,
    /// The window whose button has a bar, or may have.
    bar: Option<Window>,
}

impl State {
    /// Notes what `slot` shows from now on. A live update keeps its place among those started.
    fn keep(&mut self, slot: usize, is_first: bool, content: &PostedContent<'_>) {
        let earlier = self.shown[slot].take().filter(|_| !is_first);
        let started = earlier.map_or_else(
            || {
                self.last_started += 1;
                self.last_started
            },
            |earlier| earlier.started,
        );
        self.shown[slot] = Some(Shown {
            started,
            title: Zeroizing::new(content.title.to_owned()),
            bar: Bar::of(&content.progress),
        });
    }

    fn newest(&self, has: impl Fn(&Shown) -> bool) -> Option<&Shown> {
        let shown = self.shown.iter().flatten().filter(|shown| has(shown));
        shown.max_by_key(|shown| shown.started)
    }

    /// The newest title, copied for a call that runs with the lock free.
    fn tip(&self) -> Option<Zeroizing<String>> {
        self.newest(|_| true).map(|shown| shown.title.clone())
    }

    fn has_raised(&self) -> bool {
        self.raised.contains(&true)
    }

    fn newest_bar(&self) -> Bar {
        let newest = self.newest(|shown| shown.bar != Bar::None);
        newest.map_or(Bar::None, |shown| shown.bar)
    }
}

pub(crate) struct TraySurface<T: Tray> {
    tray: T,
    state: Mutex<State>,
}

/// The number of ends when a show or an end began.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Turn(u64);

/// Where a show goes, and whether its icon is up there.
struct Place {
    window: Window,
    is_up: bool,
}

const OVERTAKEN: &str = "an end came first";

/// The error of an end, or of a show that needs one first.
fn kept() -> PluginError {
    failed("the notification area may still have the icon")
}

fn failed(message: &str) -> PluginError {
    PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: message.to_owned(),
    }
}

impl<T: Tray> TraySurface<T> {
    pub(crate) fn new(tray: T) -> TraySurface<T> {
        TraySurface {
            tray,
            state: Mutex::default(),
        }
    }

    /// No code of the shell's or of another crate's runs under the lock, so a poisoned state is
    /// whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_current(&self, turn: Turn) -> bool {
        self.lock().ends == turn.0
    }

    /// `LiveSurface::show`, without the late post, which this surface has no use for: what the
    /// shell does after a wait for it ended goes with the live update's end.
    ///
    /// # Errors
    ///
    /// `Busy` when the shell refused; a failure of the plugin when it did not answer, or an end came
    /// meanwhile.
    fn post(
        &self,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
    ) -> Result<Outcome, PluginError> {
        let turn = Turn(self.lock().ends);
        let Some(place) = self.place(turn, slot, content.lock_screen)? else {
            return Ok(Outcome::NotificationsOff);
        };
        let name = self.name();
        let balloon = balloon_text(content.lock_screen, Some(&name));
        let balloon = balloon.filter(|_| is_first && self.tray.raises_balloons());
        let mut state = self.lock();
        if state.ends != turn.0 {
            return Err(failed(OVERTAKEN));
        }
        state.keep(slot, is_first, content);
        state.icon = Some(place.window);
        // A new icon holds nothing that is over.
        state.is_stale &= place.is_up;
        state.raised[slot] |= balloon.is_some();
        let tip = state.tip();
        let bar = state.newest_bar();
        drop(state);
        let notice = Notice {
            tip: tip.as_deref().map_or("", String::as_str),
            balloon: balloon.map_or(Balloon::Keep, Balloon::Raise),
        };
        let put = self.put_icon(turn, &place, &notice);
        self.take_back_if_overtaken(turn, place.window)?;
        put.map_err(|refusal| match refusal {
            // It is over in a moment, so the app's half is told to send the show again.
            Refusal::Refused => PluginError::Busy,
            Refusal::NoAnswer => failed("no answer from the notification area"),
        })?;
        // A bar that is not shown is no failure of the show.
        let _bar = self.draw_bar(turn, Some(place.window), bar);
        if !self.is_current(turn) {
            return Err(failed(OVERTAKEN));
        }
        Ok(Outcome::Shown)
    }

    /// The window whose icon a show uses, after an icon that has to go went: one with a balloon that
    /// is over, or that `mode` does not allow, and one of a window that is gone. `None` when the app
    /// shows no window.
    fn place(
        &self,
        turn: Turn,
        slot: usize,
        mode: PostedLockScreen<'_>,
    ) -> Result<Option<Place>, PluginError> {
        let state = self.lock();
        let icon = state.icon;
        // Without a balloon, the show's own tooltip takes the place of one that is over.
        let must_go = (state.is_stale && state.has_raised())
            || (state.raised[slot] && balloon_text(mode, Some("a name")).is_none());
        drop(state);
        let window = icon.filter(|window| self.tray.is_ours(*window));
        if let (Some(window), false) = (window, must_go) {
            return Ok(Some(Place {
                window,
                is_up: true,
            }));
        }
        if let Some(icon) = icon {
            self.clear_icon(turn, icon).map_err(|_| kept())?;
        }
        let window = window.or_else(|| self.tray.app_window());
        Ok(window.map(|window| Place {
            window,
            is_up: false,
        }))
    }

    /// Puts `notice` on the icon, and once more after `REFUSED_WAIT_MS` when the shell refuses: it
    /// can refuse for a moment. After a call without an answer nothing more is asked.
    fn put_icon(&self, turn: Turn, place: &Place, notice: &Notice<'_>) -> Result<(), Refusal> {
        let mut is_up = place.is_up;
        let mut put = self.try_icon(turn, place.window, &mut is_up, notice);
        if put == Err(Refusal::Refused) && self.is_current(turn) {
            self.tray.pause(REFUSED_WAIT_MS);
            if self.is_current(turn) {
                put = self.try_icon(turn, place.window, &mut is_up, notice);
            }
        }
        let mut state = self.lock();
        if state.ends == turn.0 {
            if put.is_ok() {
                state.is_stale = false;
            }
            if !is_up {
                // The shell took none, so there is none to remove.
                state.icon = None;
            }
        }
        put
    }

    /// Changes the icon, or adds it where the shell has none: Explorer forgets every icon when it
    /// starts again. An add that is refused can mean that the icon is there after all, so the
    /// change is made once more. `is_up` becomes true as soon as the shell may have the icon.
    fn try_icon(
        &self,
        turn: Turn,
        window: Window,
        is_up: &mut bool,
        notice: &Notice<'_>,
    ) -> Result<(), Refusal> {
        if *is_up {
            let changed = self.tray.change_icon(window, notice);
            if changed != Err(Refusal::Refused) || !self.is_current(turn) {
                return changed;
            }
        }
        let added = self.tray.add_icon(window, &self.name());
        *is_up |= added != Err(Refusal::Refused);
        if added == Err(Refusal::NoAnswer) || !*is_up || !self.is_current(turn) {
            return added.and(Err(Refusal::Refused));
        }
        self.tray.change_icon(window, notice)
    }

    /// The app's name, empty where it is not known.
    fn name(&self) -> String {
        self.tray.app_name().unwrap_or_default()
    }

    /// Deletes the icon with all it shows, for certain, and leaves the app's name as the last thing
    /// the shell was told of it.
    ///
    /// # Errors
    ///
    /// It may still be there, or Windows may keep its last text. It stays marked as one to delete.
    fn clear_icon(&self, turn: Turn, window: Window) -> Result<(), Refusal> {
        self.lock().is_stale = true;
        self.delete_for_certain(window)?;
        let mut state = self.lock();
        if state.ends == turn.0 {
            state.icon = None;
            state.is_stale = false;
            state.raised = Default::default();
        }
        Ok(())
    }

    /// A shell that says no can have the icon all the same, so only calls that it carried out
    /// count: the app's name and no balloon, then the deletion. Where one was refused, an icon with
    /// the app's name is added, which a shell that has one refuses, and deleted.
    fn delete_for_certain(&self, window: Window) -> Result<(), Refusal> {
        let name = self.name();
        let neutral = Notice {
            tip: &name,
            balloon: Balloon::Empty,
        };
        let renamed = self.tray.change_icon(window, &neutral);
        // Also when the shell did not take the name: the title is off the screen then.
        let deleted = self.tray.delete_icon(window);
        for call in [renamed, deleted] {
            if call == Err(Refusal::NoAnswer) {
                return call;
            }
        }
        if renamed.is_ok() && deleted.is_ok() {
            return Ok(());
        }
        if self.tray.is_ours(window) {
            self.tray.add_icon(window, &name)?;
            return self.tray.delete_icon(window);
        }
        // A window that is gone may get no new icon. A deletion is then enough, and after a refused
        // one a second no is all there is to go by.
        deleted.or_else(|_| match self.tray.find_icon(window) {
            Err(Refusal::Refused) => Ok(()),
            found => found.and(Err(Refusal::Refused)),
        })
    }

    /// Shows `bar` on the button of `window`, or takes the bar away from the button that has it.
    /// One that an end overtook is taken away again: that end may have looked before it was there.
    fn draw_bar(&self, turn: Turn, window: Option<Window>, bar: Bar) -> Result<(), NoButton> {
        let mut state = self.lock();
        if state.ends != turn.0 {
            return Ok(());
        }
        let window = if bar == Bar::None { state.bar } else { window };
        let Some(window) = window else {
            return Ok(());
        };
        state.bar = Some(window);
        drop(state);
        // A window that is gone took its button with it.
        let is_gone = !self.tray.is_ours(window);
        let drawn = if is_gone {
            Ok(())
        } else {
            self.tray.set_bar(window, bar)
        };
        if !self.is_current(turn) {
            if bar != Bar::None && self.tray.set_bar(window, Bar::None).is_err() {
                // The next end asks once more.
                self.lock().bar = Some(window);
            }
        } else if drawn.is_ok() && (is_gone || bar == Bar::None) {
            self.lock().bar = None;
        }
        drawn
    }

    /// Takes the icon away again when an end came since `turn`: that end may have looked before it
    /// was there.
    ///
    /// # Errors
    ///
    /// When it did.
    fn take_back_if_overtaken(&self, turn: Turn, window: Window) -> Result<(), PluginError> {
        if self.is_current(turn) {
            return Ok(());
        }
        if self.clear_icon(turn, window).is_err() {
            // The next end deletes it.
            self.lock().icon = Some(window);
        }
        Err(failed(OVERTAKEN))
    }

    /// Takes the live updates of `slots` off the screen.
    ///
    /// # Errors
    ///
    /// The icon may still be there, with a text that is over.
    fn take_down(&self, slots: &[usize]) -> Result<Removal, PluginError> {
        let mut state = self.lock();
        state.ends += 1;
        let turn = Turn(state.ends);
        for slot in slots {
            state.is_stale |= state.shown[*slot].take().is_some();
        }
        let stale_icon = state.icon.filter(|_| state.is_stale);
        let bar = state.newest_bar();
        drop(state);
        let cleared = stale_icon.map_or(Ok(()), |window| self.renew_icon(turn, window));
        if cleared == Err(Refusal::NoAnswer) {
            // The bar would wait for the same shell. The next try takes it away.
            return Err(kept());
        }
        // Also when the icon stays: the bar is the other half of what is on screen.
        let bar = self.draw_bar(turn, stale_icon, bar);
        cleared.map_err(|_| kept())?;
        Ok(if bar.is_ok() {
            Removal::Done
        } else {
            Removal::Asked
        })
    }

    /// Takes what is over off the icon. Where no balloon was raised and other live updates go on,
    /// the title of one of them takes its place; else the icon is deleted, and added again for them.
    fn renew_icon(&self, turn: Turn, window: Window) -> Result<(), Refusal> {
        let state = self.lock();
        let tip = state.tip().filter(|_| !state.has_raised());
        drop(state);
        if let Some(tip) = tip.filter(|_| self.tray.is_ours(window)) {
            let notice = Notice {
                tip: &tip,
                balloon: Balloon::Keep,
            };
            let changed = self.tray.change_icon(window, &notice);
            // The end that overtook this one answers for itself.
            if self.take_back_if_overtaken(turn, window).is_err() {
                return Ok(());
            }
            if changed.is_ok() {
                let mut state = self.lock();
                state.is_stale &= state.ends != turn.0;
            }
            if changed != Err(Refusal::Refused) {
                return changed;
            }
        }
        self.clear_icon(turn, window)?;
        self.add_again(turn, window);
        Ok(())
    }

    /// Adds the icon for the live updates that go on, with no balloon. When the shell takes none,
    /// their next show adds it.
    fn add_again(&self, turn: Turn, window: Window) {
        if !self.tray.is_ours(window) {
            return;
        }
        let mut state = self.lock();
        let tip = state.tip().filter(|_| state.ends == turn.0);
        let Some(tip) = tip else {
            return;
        };
        state.icon = Some(window);
        drop(state);
        let notice = Notice {
            tip: &tip,
            balloon: Balloon::Keep,
        };
        let place = Place {
            window,
            is_up: false,
        };
        let _added = self.put_icon(turn, &place, &notice);
        // As above.
        let _overtaken = self.take_back_if_overtaken(turn, window);
    }
}

impl<T: Tray> LiveSurface for TraySurface<T> {
    fn access(&self) -> Result<Access, PluginError> {
        Ok(Access::new(true, PromotionAccess::Unsupported, 0))
    }

    /// Windows asks the user nothing.
    fn request_notifications(&self, on_access: OnAccess) {
        on_access(self.access());
    }

    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        Ok(false)
    }

    /// A hidden live update raises no balloon, and the tooltip and the taskbar are on the user's
    /// desktop, in whose place a locked session shows another.
    fn keeps_off_lock_screen(&self) -> bool {
        true
    }

    fn show(
        &self,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
        _late: LatePost,
    ) -> Result<ShowReply, PluginError> {
        let outcome = self.post(slot, is_first, content)?;
        Ok(ShowReply {
            outcome,
            promotion: Promotion::Unsupported,
        })
    }

    fn end(&self, slot: usize) -> Result<Removal, PluginError> {
        self.take_down(&[slot])
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        let slots: [usize; MAX_LIVE_UPDATES] = std::array::from_fn(|slot| slot);
        self.take_down(&slots)
    }
}

#[cfg(test)]
mod tests;
