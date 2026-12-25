//! [`provide`]: a view whose subtree inherits a value.

use super::{BuildCx, View};
use crate::element::ElementId;
use crate::reactive::provide_to;

/// The view `make` returns, with `value` for [`inherited`](crate::inherited) to find from that
/// view and from everything in it, however deep, with no argument passed down: a setting, a
/// form's state or a service many views of one part of the app read. Nothing outside that view
/// finds it. Compose's `CompositionLocalProvider` and Flutter's `InheritedWidget` do the same.
///
/// ```
/// use framebind_core::{BuildCx, ElementId, Rgba, Signal, TextStyle, View, inherited, provide, signal};
///
/// /// How many columns this part of the app lays out in. A type of its own: the type is the key.
/// struct Columns(Signal<u32>);
///
/// fn page() -> impl View {
///     provide(Columns(signal(2)), grid)
/// }
///
/// fn grid() -> impl View {
///     let columns = inherited::<Columns>().map(|found| found.0);
///     move |cx: &mut BuildCx| -> ElementId {
///         cx.text(
///             move || columns.map_or(1, |columns| columns.get()).to_string(),
///             || (TextStyle::new(16.0), Rgba(0, 0, 0, 255)),
///         )
///     }
/// }
/// ```
///
/// - **Make the view inside `make`.** `make` and the build of what it returns both run where the
///   value is found, so a lookup in the body of a function that returns a view works, as in
///   `grid`. A view made before the call and moved into `make` has run its function's body
///   already: a lookup there missed the value.
/// - **The type is the key.** The nearest value of a type wins, so a `provide` inside another
///   one of the same type hides the outer value from its own view only. Use a type of your own,
///   never a shared one such as `String`, which another crate may pick too. An `Rc<Service>` is
///   found as `inherited::<Rc<Service>>()`, not as `Service`. For several values, nest the calls
///   or provide one struct.
/// - **Not reactive by itself.** For a value that changes, provide a
///   [`Signal`](crate::Signal), or a struct of signals: a binding that reads the signal
///   follows it.
/// - **Lifetime.** The value drops when the view goes, after its
///   [`on_cleanup`](crate::on_cleanup) callbacks and once its signals are freed, or with a view
///   that is never built. An `Rc` from `inherited` that a handler or the app still holds keeps
///   the value alive past that.
/// - **Keys and secrets.** Do not provide key material. A lock does not clear the value:
///   [`wipe_sensitive`](crate::wipe_sensitive) reaches neither a provided value nor the app's
///   signals. Provide a handle to a store that the lock clears, or provide below the part of the
///   screen that the lock replaces, so the value goes with it. For secret text, provide a
///   `Signal` of an [`EditBuffer::new_secret`](crate::EditBuffer::new_secret) and set it to a
///   new one at the lock: the old buffer wipes itself as it drops.
///
/// It adds a scope and no element.
///
/// # Panics
///
/// When it is built with no current scope, which a view never is.
pub fn provide<T: 'static, V: View>(value: T, make: impl FnOnce() -> V) -> impl View {
    move |cx: &mut BuildCx| -> ElementId { provide_to(value, || make().build(cx)) }
}
