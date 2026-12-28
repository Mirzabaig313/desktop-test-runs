//! [`provide`]: a view whose subtree inherits a value.

use super::{BuildCx, View};
use crate::element::ElementId;
use crate::reactive::provide_to;

/// The view `make` returns, with `value` for [`inherited`](crate::inherited) to find from that view
/// and everything in it. Like Compose's `CompositionLocalProvider` and Flutter's `InheritedWidget`.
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
/// - **Make the view inside `make`.** A view made before the call has already run its function's
///   body, and a lookup there missed the value.
/// - **The type is the key.** The nearest value of a type wins. Use a type of your own, never a
///   shared one such as `String`, which another crate may pick too. An `Rc<Service>` is found as
///   `inherited::<Rc<Service>>()`.
/// - **It is not reactive.** For a value that changes, provide a [`Signal`](crate::Signal).
/// - **Lifetime.** The value drops with the view, after its [`on_cleanup`](crate::on_cleanup)
///   callbacks. An `Rc` from `inherited` keeps it alive longer.
/// - **Provide no keys or secrets.** [`wipe_sensitive`](crate::wipe_sensitive) reaches neither a
///   provided value nor the app's signals. Provide a handle to a store that your lock clears. For
///   secret text, provide a `Signal` of an
///   [`EditBuffer::new_secret`](crate::EditBuffer::new_secret) that the lock replaces with a new
///   one.
///
/// # Panics
///
/// When it is built with no current scope, which does not happen to a view in an app.
pub fn provide<T: 'static, V: View>(value: T, make: impl FnOnce() -> V) -> impl View {
    move |cx: &mut BuildCx| -> ElementId { provide_to(value, || make().build(cx)) }
}
