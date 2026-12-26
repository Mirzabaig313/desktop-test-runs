//! The field a waiting [`clipboard_cut`](crate::clipboard_cut) belongs to: named by the flush
//! after the cut, and the cut dropped once that field could no longer take a tap or a key.

use framebind_text::EditBuffer;

use super::App;
use crate::accessibility;
use crate::element::ElementId;
use crate::reactive::{Signal, untrack};
use crate::text_input::TextInputSlot;

impl App {
    /// After a flush: names the field of a cut that waits for its confirmation (the focused
    /// field whose buffer is the cut's), or drops the cut when no such field has the focus,
    /// or when its field lost the focus or was disabled since (see [`App::cut_field_usable`]).
    /// A cut dropped once stays dropped, so a field that is focused or enabled again deletes
    /// nothing at a late confirmation. A cut of a text a secret field shows is refused whole,
    /// its queued copy withdrawn (`Outbox::refuse_cut`).
    pub(super) fn sync_cut(&self) {
        let Some((buffer, element)) = self.outbox.waiting_cut() else {
            return;
        };
        if self.is_shown_in_secret_input(buffer) {
            self.outbox.refuse_cut();
            return;
        }
        let field = element.or_else(|| self.focused_input().map(|(id, _)| id));
        match field {
            Some(e) if self.cut_field_usable(e, buffer) => {
                if element.is_none() {
                    self.outbox.name_cut_field(e);
                }
            }
            _ => self.outbox.cancel_cut(),
        }
    }

    /// Whether a field of a secret kind, or one over a secret buffer, shows `buffer`
    /// ([`App::is_secret_input`]): the kind decides, not the buffer alone, so a plain buffer in a
    /// secret field counts. Only a waiting cut asks, so the scan of the tree costs nothing at rest.
    fn is_shown_in_secret_input(&self, buffer: Signal<EditBuffer>) -> bool {
        let inputs: Vec<TextInputSlot> = {
            let tree = self.tree.borrow();
            tree.elements
                .iter()
                .filter_map(|e| e.text_input.clone())
                .collect()
        };
        // Read with no tree borrow held: a field's config is app code.
        inputs
            .iter()
            .filter(|input| self.rt.enter(|| same_buffer(input.buffer, buffer)))
            .any(|input| self.is_secret_input(input))
    }

    /// Whether the cut from `buffer` in field `e` may still delete: `e` has the focus, its
    /// text input edits `buffer`, and it is neither [disabled](crate::Semantics::disabled)
    /// nor its [enabled value](crate::BuildCx::bind_enabled) false, and its config is not
    /// [read-only](crate::InputConfig::read_only).
    pub(super) fn cut_field_usable(&self, e: ElementId, buffer: Signal<EditBuffer>) -> bool {
        let Some((focused, input)) = self.focused_input() else {
            return false;
        };
        if focused != e || !self.rt.enter(|| same_buffer(input.buffer, buffer)) {
            return false;
        }
        if self.is_read_only_input(&input) {
            return false;
        }
        let disabled = self
            .tree
            .borrow()
            .elements
            .get(e)
            .is_none_or(accessibility::disabled);
        // Read with no tree borrow held: a memo may run app code.
        !disabled && self.activation_open(e)
    }
}

/// Whether `a` and `b` are one signal. `Signal` has no equality of its own; each signal's
/// value is its own allocation, so two handles read the same value only when they are one
/// signal. False when either is disposed. Call inside [`Runtime::enter`](crate::Runtime::enter).
fn same_buffer(a: Signal<EditBuffer>, b: Signal<EditBuffer>) -> bool {
    untrack(|| a.try_with(|x| b.try_with(|y| std::ptr::eq(x, y))))
        .flatten()
        .unwrap_or(false)
}
