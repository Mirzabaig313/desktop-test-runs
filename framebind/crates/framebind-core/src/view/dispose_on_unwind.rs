use crate::reactive::Scope;

/// A row's scope while the row builds. Disposed if the build unwinds, kept by
/// [`DisposeOnUnwind::defuse`].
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
            // Still inside the runtime: the panic unwinds through the flush.
            scope.dispose();
        }
    }
}
