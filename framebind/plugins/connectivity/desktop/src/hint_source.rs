//! The plugin's [`NetworkSource`] over Windows' connectivity hint: one read per `state` call, and
//! two registrations while the engine watches, one for the hint and one for the IP routes. The
//! hint's callback comes when the level or the cost changes; the kind follows the interface of the
//! default route, which can change with neither (a cable into a laptop on Wi-Fi).
//!
//! Windows runs the callbacks on threads of its own, two at once too. Each reads the hint and the
//! interface anew and reports them under the watch's turn lock, so the newest report is the newest
//! reading, whichever callback comes last; the engine drops a state equal to the last one. `stop`
//! waits for a running callback ([`Registration`]), so it takes neither that lock nor any that a
//! callback waits for. The slot of the registrations has a lock of its own, which no callback
//! takes, and the two are never held together.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::{NetworkSource, OnChange};

use crate::hint_rules::{ConnectivityHint, connectivity_of};

/// What the platform calls at each change, from any thread, two at once too.
pub(crate) type OnSystemChange = Arc<dyn Fn() + Send + Sync>;

/// A registration for changes. Dropping it ends it and waits for the callback that runs: none
/// runs or comes after the drop. It is not dropped inside a callback.
pub(crate) trait Registration: Send {}

/// The system's calls.
pub(crate) trait Hints: Send + Sync {
    /// The hint now; `None` when the system has none or its call fails.
    fn hint(&self) -> Option<ConnectivityHint>;

    /// The type of the interface that carries the default route; `None` with no such route.
    fn interface_type(&self) -> Option<u32>;

    /// Calls `on_change` once at the start and then at each change of the hint; `None` when the
    /// system refuses. The first call can come before this returns.
    fn register_hint(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>>;

    /// Calls `on_change` at each change of an IP route, with none at the start; `None` when the
    /// system refuses, or has no hint. A call can come before this returns.
    fn register_routes(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>>;
}

/// The registrations of a watch, for the routes and for the hint. Dropped, it ends both.
type Registrations = [Box<dyn Registration>; 2];

/// The device's network over [`Hints`]. Dropped with a start in effect, it ends its registrations.
pub(crate) struct HintSource {
    hints: Arc<dyn Hints>,
    /// The watch's registrations, from `start` to `stop`.
    registrations: Mutex<Option<Registrations>>,
    /// Told when a callback is about to wait for the turn of another.
    #[cfg(test)]
    pub(crate) waiting: Option<std::sync::mpsc::Sender<()>>,
}

impl HintSource {
    /// A source over `hints`. It calls nothing.
    pub(crate) fn new(hints: Arc<dyn Hints>) -> HintSource {
        HintSource {
            hints,
            registrations: Mutex::new(None),
            #[cfg(test)]
            waiting: None,
        }
    }

    /// A poisoned lock is taken over: it guards a move of the slot's value only.
    fn registrations(&self) -> MutexGuard<'_, Option<Registrations>> {
        self.registrations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The state the system gives now; `None` for "not known".
fn read(hints: &dyn Hints) -> Option<Connectivity> {
    connectivity_of(hints.hint()?, || hints.interface_type())
}

impl NetworkSource for HintSource {
    fn read(&self) -> Result<Connectivity, PluginError> {
        read(&*self.hints).ok_or(PluginError::Missing)
    }

    fn start(&self, on_change: OnChange) -> Result<(), PluginError> {
        let hints = Arc::clone(&self.hints);
        let turn = Mutex::new(());
        #[cfg(test)]
        let waiting = self.waiting.clone();
        let on_system_change: OnSystemChange = Arc::new(move || {
            #[cfg(test)]
            if let (Err(std::sync::TryLockError::WouldBlock), Some(waiting)) =
                (turn.try_lock(), &waiting)
            {
                let _ = waiting.send(());
            }
            // Held over the report, as the engine asks of a source with two callbacks at once. It
            // guards no value, so one poisoned by a panic in the report is taken over.
            let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
            on_change(read(&*hints));
        });
        // The routes first: the hint's registration brings the first report, so a change of either
        // after that report is told. A refused hint drops the routes' registration here.
        let routes = self
            .hints
            .register_routes(Arc::clone(&on_system_change))
            .ok_or(PluginError::Missing)?;
        let hint = self
            .hints
            .register_hint(on_system_change)
            .ok_or(PluginError::Missing)?;
        let replaced = self.registrations().replace([routes, hint]);
        drop(replaced);
        Ok(())
    }

    fn stop(&self) {
        let registrations = self.registrations().take();
        drop(registrations);
    }
}
