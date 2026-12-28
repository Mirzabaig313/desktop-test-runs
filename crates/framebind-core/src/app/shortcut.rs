//! App-level key shortcuts ([`BuildCx::on_shortcut`](crate::BuildCx::on_shortcut)).

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{App, Routed};
use crate::accessibility;
use crate::element::ElementId;
use crate::text_input::{Key, KeyEvent, Modifiers};

impl App {
    /// Whether a shown element has a shortcut for `key` with exactly `mods`
    /// ([`BuildCx::on_shortcut`](crate::BuildCx::on_shortcut)). A host asks it to enable the menu
    /// item that sends the key. A focused field or a focus move may still take the key first (see
    /// [`App::key_event`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub fn has_shortcut(&self, key: Key, mods: Modifiers) -> bool {
        self.shortcut_target(key, mods).is_some()
    }

    /// Runs the shortcut registered last for a key that nothing else handled. A repeat is taken
    /// without a call. Returns `Edited`, so the keyboard focus ring does not switch on.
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
                &|el| {
                    el.rare
                        .made()?
                        .shortcuts
                        .get_mut(index)
                        .map(|s| &mut s.handler)
                },
                |h| h(),
            )
        }));
        if self.flush_then_finish(ran) {
            Routed::Edited
        } else {
            Routed::Unhandled
        }
    }

    /// The element and index of the shown binding of `key` with `mods` that was made last.
    fn shortcut_target(&self, key: Key, mods: Modifiers) -> Option<(ElementId, usize)> {
        let tree = self.tree.borrow();
        tree.shortcut_targets.iter().rev().find_map(|&id| {
            let element = tree.elements.get(id)?;
            let index = element
                .rare
                .shortcuts
                .iter()
                .position(|s| s.key == key && s.mods == mods)?;
            accessibility::shown(&tree, &self.hits, id).then_some((id, index))
        })
    }
}
