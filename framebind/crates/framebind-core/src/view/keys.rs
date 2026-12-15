//! Keys a focused element claims: [`BuildCx::on_key`].

use super::{BuildCx, owned};
use crate::element::{ElementId, KeyHandler};
use crate::text_input::KeyEvent;

impl BuildCx<'_> {
    /// Offers `f` the keys that arrive while `e` or an element inside it has the focus, so a
    /// custom control takes the arrows, Page Up and Page Down or any other key but Tab. `f`
    /// returns true when it takes the key; [`App::key_event`](crate::App::key_event) then
    /// returns true and switches to key mode, as a focus move does.
    ///
    /// The handlers from the focus up are asked in turn, the nearest first, until one takes
    /// the key. A handler is passed over while its element is not shown (hidden or faded out,
    /// or neither painted nor built since the last paint under a shown element), is behind a
    /// shown [modal](crate::Semantics::modal) element, is
    /// [disabled](crate::Semantics::disabled), or has an [enabled value](Self::bind_enabled)
    /// that reads false. A repeat of a held key reaches `f` with [`KeyEvent::repeat`] set.
    ///
    /// The order `key_event` tries a key in: Tab; the context-menu key's
    /// [`on_context_key`](Self::on_context_key) handler; the focused field's own keys; these
    /// claims; the [adjustable keys](Self::on_adjust); the arrows' focus moves (a focus group's
    /// among them); Enter and Space on the focused element; [shortcuts](Self::on_shortcut).
    /// Tab never reaches a claim. The context-menu key reaches the claims only when no
    /// `on_context_key` handler took it: when the nearest one is on a disabled element, a claim
    /// above it may take the key.
    ///
    /// While a text input has the focus no claim is asked, so a field's keys, a secret field's
    /// characters among them, reach no other handler.
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped. It
    /// runs as the other handlers do (a fresh scope below the current one for each call).
    pub fn on_key(&mut self, e: ElementId, f: impl FnMut(KeyEvent) -> bool + 'static) {
        let mut handler: Option<KeyHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_key, &mut handler);
        }
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(handler);
    }
}
