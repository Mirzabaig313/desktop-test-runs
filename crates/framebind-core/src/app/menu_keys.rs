//! The keys of a focused field's own menu ([`BuildCx::on_menu_key`](crate::BuildCx::on_menu_key)):
//! the first step of [`App::key_event`], before Tab and before the field.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{App, Routed};
use crate::accessibility;
use crate::element::ElementId;
use crate::reactive::untrack;
use crate::text_input::{Key, KeyEvent, Modifiers};

/// Whether `e` is one of the keys that work a menu. A typed character is none but the space, so
/// what is typed into a field never reaches its menu's handler.
fn works_a_menu(e: KeyEvent) -> bool {
    let named = matches!(
        e.key,
        Key::Up
            | Key::Down
            | Key::Left
            | Key::Right
            | Key::Home
            | Key::End
            | Key::Enter
            | Key::Escape
            | Key::Char(' ')
    );
    // Tab is never one: it closes the menu through the focus move and moves on.
    named && e.modifiers == Modifiers::default()
}

impl App {
    /// Whether the focused field's own menu shows and takes the keys that work it
    /// ([`BuildCx::on_menu_key`](crate::BuildCx::on_menu_key)), which the field composing, a
    /// disabled field and a shown modal element over it each end.
    ///
    /// A platform whose text system gets a field's Escape or Space before the app asks this, and
    /// hands both to [`App::key_event`] while it is true. Allocates nothing.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub fn menu_keys_wanted(&self) -> bool {
        self.menu_key_target().is_some()
    }

    /// Offers `e` to the focused field's menu. `Edited` when it took the key, so the keyboard focus
    /// ring does not switch on for the field.
    pub(super) fn menu_key(&self, e: KeyEvent) -> Routed {
        if !works_a_menu(e) {
            return Routed::Unhandled;
        }
        let Some(field) = self.menu_key_target() else {
            return Routed::Unhandled;
        };
        let mut taken = false;
        let ran = catch_unwind(AssertUnwindSafe(|| {
            self.call_at(
                field,
                &|el| Some(&mut el.rare_keys.as_mut()?.menu.as_mut()?.handler),
                |h| taken = h(e),
            );
            taken
        }));
        if !self.flush_then_finish(ran) {
            return Routed::Unhandled;
        }
        // An Escape the menu takes but leaves the menu showing goes on as if the menu had none,
        // so a `shown` that stays true never holds Escape (and the field's Back) for ever.
        if e.key == Key::Escape && self.menu_key_target() == Some(field) {
            return Routed::Unhandled;
        }
        Routed::Edited
    }

    /// The focused field, when its menu takes keys now.
    fn menu_key_target(&self) -> Option<ElementId> {
        let (field, input) = self.keyboard_input()?;
        let shown = {
            let tree = self.tree.borrow();
            let el = tree.elements.get(field)?;
            let shown = el.rare_keys.as_ref()?.menu.as_ref()?.shown;
            let open = !accessibility::disabled(el)
                && accessibility::shown_or_new(&tree, &self.hits, field);
            open.then_some(shown)?
        };
        // Read with no borrow held: a memo runs the widget's code.
        let wants = self.rt.enter(|| {
            untrack(|| {
                let composes = input.buffer.with(|b| b.composing().is_some());
                !composes && shown.try_get() == Some(true)
            })
        });
        (wants && self.activation_open(field)).then_some(field)
    }
}
