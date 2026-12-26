//! Keys a focused element claims ([`BuildCx::on_key`]), and the ones a text field gives up while its
//! own menu shows ([`BuildCx::on_menu_key`]).

use super::{BuildCx, owned};
use crate::element::{ArrowHandler, ElementId, KeyHandler, MenuKeys, RareKeys};
use crate::reactive::Memo;
use crate::text_input::{Key, KeyEvent};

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
    /// The order `key_event` tries a key in: the keys of a focused field's menu while it shows
    /// ([`on_menu_key`](Self::on_menu_key)); Tab; the context-menu key's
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

    /// Offers `f` each arrow key that is about to move the focus from inside a child of `e`, so a
    /// container whose children lie in rows and columns says where the focus goes. `f` gets the
    /// key ([`Key::Up`], [`Key::Down`], [`Key::Left`] or [`Key::Right`]) and the child of `e` that
    /// holds the focus. It returns true when it takes the key, most often after
    /// [`move_focus`](crate::move_focus); on false the focus moves in its usual order.
    ///
    /// It comes later than a claim ([`on_key`](Self::on_key)): a slider in a child keeps its
    /// arrows, and inside a [focus group](Self::set_focus_group) they move from member to member
    /// and never come here. From a text input only Up and Down come, when they leave the field.
    /// The nearest container from the focus up is asked, and no other. It is not asked while `e`
    /// is not shown or lies behind a shown [modal](crate::Semantics::modal) element.
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped.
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
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(handler);
    }

    /// Offers `f` the keys that work a menu while the text input `field` has the focus and `shown`
    /// reads true, before the field and before Tab: so the menu a field opens is used from the
    /// keyboard, and the field keeps the focus and its selection. `f` returns true when it takes
    /// the key; false lets the key go on as ever. `shown` is the menu's own state.
    ///
    /// The keys are Up, Down, Left, Right, Home, End, Enter, Escape and Space, each with no
    /// modifier held. Tab is never one: it moves the focus on, which closes the menu. An Escape
    /// `f` takes while `shown` stays true goes on as if the menu had no handler, so a menu that
    /// does not hide never holds Escape. No other key comes here: **a character typed into the
    /// field, a secret field's above all, never reaches `f`**. A menu that closes on typing follows
    /// the field's buffer.
    ///
    /// `f` is not asked while `shown` reads false, while the field composes (an input method has
    /// the keys then), while `field` is disabled or behind a shown
    /// [modal](crate::Semantics::modal) element, and for a `field` that is no
    /// [text input](Self::text_input). A repeat of a held key comes with [`KeyEvent::repeat`] set.
    /// A platform that gives a field's Escape or Space to something else first asks
    /// [`App::menu_keys_wanted`](crate::App::menu_keys_wanted).
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped.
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
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(keys);
    }
}
