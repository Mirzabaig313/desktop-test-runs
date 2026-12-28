use super::App;
use crate::lifecycle::Lifecycle;
use crate::view::Env;

impl App {
    /// Tells the app whether it takes input while shown: false while a system dialog covers it or
    /// the system shows its recent apps. [`Env::lifecycle`] is `Active` or `Inactive` accordingly
    /// while in the foreground, and stays `Background` otherwise. Wipes and drops nothing, unlike
    /// [`App::set_foreground`].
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

/// Writes `lifecycle` to [`Env::lifecycle`] when it differs. Runs inside the app's runtime.
pub(super) fn write_lifecycle(env: Env, lifecycle: Lifecycle) {
    if env.lifecycle.get_untracked() != lifecycle {
        env.lifecycle.set(lifecycle);
    }
}
