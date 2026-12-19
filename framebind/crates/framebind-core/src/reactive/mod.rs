//! Fine-grained reactivity in the SolidJS / Floem style.
//!
//! - [`Signal`] holds a value. Reading it inside an effect or memo subscribes that observer.
//! - [`Memo`] derives a value from signals, recomputes lazily, and notifies its dependants only
//!   when the new value differs from the old one.
//! - [`effect()`] runs a side effect once now, then again at [`Runtime::flush`] after a
//!   dependency changed.
//! - [`Scope`] owns everything created inside [`Scope::run`]; disposing it frees them all.
//!
//! Every handle is a `Copy`, `!Send` generational id into an arena owned by a [`Runtime`].
//! The functions here find that runtime through a thread-local set by [`Runtime::enter`], so
//! calling them outside `enter` panics.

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
