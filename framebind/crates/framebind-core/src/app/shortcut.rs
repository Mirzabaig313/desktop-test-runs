//! App-level key shortcuts ([`BuildCx::on_shortcut`](crate::BuildCx::on_shortcut)).

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{App, Routed};
use crate::accessibility;
use crate::element::ElementId;
use crate::text_input::{Key, KeyEvent, Modifiers};

impl App {
    /// Whether `key` with exactly `mods` is bound now with
    /// [`BuildCx::on_shortcut`](crate::BuildCx::on_shortcut) on an element that is shown, not
    /// behind a shown modal element. A host asks it to enable a menu item that sends the key. It
    /// runs nothing and allocates nothing, and it does not say who else takes the key first: a
    /// focused field or the focus moves ([`App::key_event`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub fn has_shortcut(&self, key: Key, mods: Modifiers) -> bool {
        self.shortcut_target(key, mods).is_some()
    }

    /// A key the focus moves and the focused field left unhandled: the shortcut made last for
    /// it on a shown element runs. A repeat is taken with no call. The result is `Edited`, so
    /// the keyboard focus ring does not switch on.
    pub(super) fn shortcut_key(&self, e: KeyEvent) -> Routed {
        let Some((target, index)) = self.shortcut_target(e.key, e.modifiers) else {
            return Routed::Unhandled;
        };
        if e.repeat {
            return Routed::Edited;
        }
        let ran = catch_unwind(AssertUnwindSafe(|| {
            self.call_at(
                target,
                &|el| el.shortcuts.get_mut(index).map(|s| &mut s.handler),
                |h| h(),
            )
        }));
        if self.flush_then_finish(ran) {
            Routed::Edited
        } else {
            Routed::Unhandled
        }
    }

    /// The element and the place of the binding of `key` with `mods` made last among the shown
    /// ones. No allocation: it walks the registration list from its end.
    fn shortcut_target(&self, key: Key, mods: Modifiers) -> Option<(ElementId, usize)> {
        let tree = self.tree.borrow();
        tree.shortcut_targets.iter().rev().find_map(|&id| {
            let element = tree.elements.get(id)?;
            let index = element
                .shortcuts
                .iter()
                .position(|s| s.key == key && s.mods == mods)?;
            accessibility::shown(&tree, &self.hits, id).then_some((id, index))
        })
    }
}
