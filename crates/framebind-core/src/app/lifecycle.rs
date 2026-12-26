//! The app's lifecycle as the host tells it ([`App::set_active`]), and the write of
//! [`Env::lifecycle`] that [`App::set_foreground`] shares.

use super::App;
use crate::lifecycle::Lifecycle;
use crate::view::Env;

impl App {
    /// Tells the app whether it takes input while shown: false while a system dialog covers it
    /// or the system shows its list of recent apps, true again after. [`Env::lifecycle`] is
    /// `Active` or `Inactive` by it while the app is in the foreground, and stays `Background`
    /// otherwise; the value is kept for the return to the foreground
    /// ([`App::set_foreground`]). Only a change writes the signal. It wipes nothing and drops
    /// nothing: that is the background's ([`App::set_foreground`] with false).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
        let env = self.env;
        self.rt.enter(|| {
            let foreground = env.foreground.get_untracked();
            write_lifecycle(env, Lifecycle::of(foreground, active));
        });
        self.flush_then_wipe();
    }
}

/// Writes `lifecycle` to [`Env::lifecycle`] when it differs. Inside the app's runtime.
pub(super) fn write_lifecycle(env: Env, lifecycle: Lifecycle) {
    if env.lifecycle.get_untracked() != lifecycle {
        env.lifecycle.set(lifecycle);
    }
}
