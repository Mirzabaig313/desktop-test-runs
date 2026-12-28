//! The plugin's [`NetworkSource`] over Windows' connectivity hint: one read per `state` call, and
//! two registrations while the engine watches, for the hint and for the IP routes. The hint's
//! callback comes when the level or the cost changes. The kind can change with neither, as when a
//! cable goes into a laptop on Wi-Fi.
//!
//! Windows runs the callbacks on threads of its own, two at once too. Each reads the hint and the
//! interface anew and reports them under a turn lock, so the newest report is the newest reading.
//! `stop` waits for a running callback, so it must never take the turn lock or any lock a callback
//! waits for. The slot of the registrations has a lock of its own, which no callback takes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::{NetworkSource, OnChange};

use crate::hint_rules::{ConnectivityHint, connectivity_of};

/// Called at each change, from any thread, two at once too.
pub(crate) type OnSystemChange = Arc<dyn Fn() + Send + Sync>;

/// A registration for changes. Dropping it ends it and waits for a running callback: none runs or
/// comes after the drop. It must not be dropped inside a callback.
pub(crate) trait Registration: Send {}

pub(crate) trait Hints: Send + Sync {
    /// `None` when the system has no hint or its call fails.
    fn hint(&self) -> Option<ConnectivityHint>;

    fn interface_type(&self) -> Option<u32>;

    /// Calls `on_change` once at the start and then at each change of the hint. The first call can
    /// come before this returns. `None` when the system refuses.
    fn register_hint(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>>;

    /// Calls `on_change` at each change of an IP route, with none at the start. A call can come
    /// before this returns. `None` when the system refuses, or has no hint.
    fn register_routes(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>>;
}

/// For the routes and for the hint.
type Registrations = [Box<dyn Registration>; 2];

/// The device's network over [`Hints`]. Dropping it ends its registrations.
pub(crate) struct HintSource {
    hints: Arc<dyn Hints>,
    registrations: Mutex<Option<Registrations>>,
    /// Told when a callback is about to wait for the turn of another.
    #[cfg(test)]
    pub(crate) waiting: Option<std::sync::mpsc::Sender<()>>,
}

impl HintSource {
    pub(crate) fn new(hints: Arc<dyn Hints>) -> HintSource {
        HintSource {
            hints,
            registrations: Mutex::new(None),
            #[cfg(test)]
            waiting: None,
        }
    }

    /// A poisoned lock is taken over: only a move of the slot's value runs under it.
    fn registrations(&self) -> MutexGuard<'_, Option<Registrations>> {
        self.registrations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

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
            // Held over the report, as `NetworkSource::start` asks of a source with two callbacks
            // at once. It guards no value, so one poisoned by a panic in the report is taken over.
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
