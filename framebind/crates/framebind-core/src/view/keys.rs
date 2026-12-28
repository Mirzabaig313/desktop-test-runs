//! Keys a focused element claims, and the ones a text field gives up while its own menu shows.

use super::{BuildCx, owned};
use crate::element::{ArrowHandler, ElementId, KeyHandler, MenuKeys, RareKeys};
use crate::reactive::Memo;
use crate::text_input::{Key, KeyEvent};

impl BuildCx<'_> {
    /// Offers `f` the keys that arrive while `e` or an element inside it has the focus, any key but
    /// Tab. `f` returns true when it takes the key.
    ///
    /// The handlers from the focus up are asked in turn until one takes the key. A handler is
    /// passed over while its element is hidden, behind a [modal](crate::Semantics::modal) element,
    /// [disabled](crate::Semantics::disabled), or has an [enabled value](Self::bind_enabled) that
    /// reads false. A repeat of a held key has [`KeyEvent::repeat`] set.
    ///
    /// While a text input has the focus no claim is asked, so what is typed into a field reaches no
    /// other handler. An [`on_context_key`](Self::on_context_key) handler gets the context-menu key
    /// first. [`App::key_event`](crate::App::key_event) lists the whole order.
    ///
    /// A later call replaces the handler. A claimed key shows the focus ring.
    pub fn on_key(&mut self, e: ElementId, f: impl FnMut(KeyEvent) -> bool + 'static) {
        let handler: KeyHandler = Box::new(owned(f));
        self.set_handler(e, handler, |el| &mut el.on_key);
    }

    /// Offers `f` each arrow key about to move the focus from inside a child of `e`, so that a
    /// container with rows and columns decides where the focus goes. `f` gets the key and the child
    /// of `e` that holds the focus. It returns true when it takes the key, usually after
    /// [`move_focus`](crate::move_focus).
    ///
    /// Claimed keys ([`on_key`](Self::on_key)), a slider's arrows and moves inside a [focus
    /// group](Self::set_focus_group) come first. From a text input only an Up or Down that leaves
    /// the field arrives. Only the nearest container above the focus is asked, and only while it
    /// can be reached.
    ///
    /// A later call replaces the handler.
    pub fn on_arrow_key(
        &mut self,
        e: ElementId,
        mut f: impl FnMut(Key, ElementId) -> bool + 'static,
    ) {
        let mut handler: Option<ArrowHandler> =
            Some(Box::new(owned(move |(key, child): (Key, ElementId)| {
                f(key, child)
            })));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            let keys = element
                .rare_keys
                .get_or_insert_with(Box::<RareKeys>::default);
            std::mem::swap(&mut keys.arrow, &mut handler);
        }
        // The replaced or refused handler drops with no borrow held.
        drop(handler);
    }

    /// Offers `f` the keys that work a menu while the text input `field` has the focus and `shown`
    /// reads true. They come before the field and before Tab, so the field keeps the focus and its
    /// selection. `f` returns true when it takes the key.
    ///
    /// The keys are Up, Down, Left, Right, Home, End, Enter, Escape and Space without modifiers.
    /// **No other typed character reaches `f`**, so a secret field's text stays in the field. A
    /// menu that closes on typing follows the field's buffer. An Escape that `f` takes while
    /// `shown` stays true goes on as if there were no handler.
    ///
    /// `f` is not asked while the field composes, is disabled or lies behind a
    /// [modal](crate::Semantics::modal) element. A repeat of a held key has [`KeyEvent::repeat`]
    /// set.
    ///
    /// A later call replaces the handler.
    pub fn on_menu_key(
        &mut self,
        field: ElementId,
        shown: Memo<bool>,
        f: impl FnMut(KeyEvent) -> bool + 'static,
    ) {
        let mut keys = Some(MenuKeys {
            shown,
            handler: Some(Box::new(owned(f))),
        });
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(field) {
            let rare = element
                .rare_keys
                .get_or_insert_with(Box::<RareKeys>::default);
            std::mem::swap(&mut rare.menu, &mut keys);
        }
        // The replaced or refused handler drops with no borrow held.
        drop(keys);
    }
}
