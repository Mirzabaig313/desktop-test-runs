//! The guard that disposes a keyed row's scope when the row's build unwinds.

use crate::reactive::Scope;

/// A key's scope while its row builds: disposed (with what the build made so far) when the
/// build unwinds, kept once [`DisposeOnUnwind::defuse`] runs.
pub(super) struct DisposeOnUnwind(pub(super) Option<Scope>);

impl DisposeOnUnwind {
    pub(super) fn scope(&self) -> Scope {
        self.0.expect("not defused yet")
    }

    pub(super) fn defuse(mut self) -> Scope {
        self.0.take().expect("defused once")
    }
}

impl Drop for DisposeOnUnwind {
    fn drop(&mut self) {
        if let Some(scope) = self.0.take() {
            // Still inside the runtime: the panic unwinds through the flush that ran us.
            scope.dispose();
        }
    }
}
