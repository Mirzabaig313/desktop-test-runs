//! Fine-grained reactivity: [`Signal`], [`Memo`], [`effect()`] and the [`Scope`]s that own them.
//!
//! Every handle is a `Copy`, `!Send` generational id into an arena owned by a [`Runtime`]. The
//! functions here find that runtime through a thread-local set by [`Runtime::enter`] and panic
//! outside it.

mod effect;
mod memo;
mod runtime;
mod scope;
mod signal;

#[cfg(test)]
mod tests;

pub use effect::effect;
pub(crate) use effect::{Tracker, tracker};
pub use memo::{Memo, memo};
pub(crate) use runtime::provide_to;
pub(crate) use runtime::{FOREIGN_HANDLE, current_runtime_id, extension, read_only};
pub use runtime::{FlushReport, Runtime, app_local, inherited, untrack};
#[cfg(debug_assertions)]
pub(crate) use scope::reads_below;
pub(crate) use scope::{CallScopes, lasting_owner, owner_disposed, scope_below};
pub use scope::{Scope, create_root_scope, create_scope, on_cleanup};
pub use signal::{Signal, signal};
