//! The field a waiting [`clipboard_cut`](crate::clipboard_cut) belongs to. The cut is dropped once
//! that field could no longer take a tap or a key.

use framebind_text::EditBuffer;

use super::App;
use crate::accessibility;
use crate::element::ElementId;
use crate::reactive::{Signal, untrack};
use crate::text_input::TextInputSlot;

impl App {
    /// After a flush: names the field of a cut that waits for its confirmation, or drops the cut
    /// when that field can no longer be edited. A dropped cut stays dropped. A cut of text that a
    /// secret field shows is refused, and its queued copy withdrawn.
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

    /// Whether a secret field shows `buffer`. A plain buffer in a field of a secret kind counts.
    fn is_shown_in_secret_input(&self, buffer: Signal<EditBuffer>) -> bool {
        let inputs: Vec<TextInputSlot> = {
            let tree = self.tree.borrow();
            tree.elements
                .iter()
                .filter_map(|e| e.rare.text_input.clone())
                .collect()
        };
        // Read with no tree borrow held: a field's config is app code.
        inputs
            .iter()
            .filter(|input| self.rt.enter(|| same_buffer(input.buffer, buffer)))
            .any(|input| self.is_secret_input(input))
    }

    /// Whether the cut from `buffer` in field `e` may still delete: `e` has the focus, edits
    /// `buffer`, and is neither disabled nor read-only.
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

/// Whether `a` and `b` are the same signal. Each signal's value is its own allocation, so comparing
/// addresses is enough. False when either is disposed.
fn same_buffer(a: Signal<EditBuffer>, b: Signal<EditBuffer>) -> bool {
    untrack(|| a.try_with(|x| b.try_with(|y| std::ptr::eq(x, y))))
        .flatten()
        .unwrap_or(false)
}
