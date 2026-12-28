//! Autofill: which hinted fields can be filled now, and the fill of one. The same rule decides
//! both, so a field that was hidden or disabled since it was listed takes no fill.
//!
//! The text comes from another program, so it goes through the field's edit filter as a paste does.
//! A refusal logs nothing.

use std::cell::Cell;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::EditBuffer;

use super::App;
use crate::accessibility::{self, PaintOrder};
use crate::autofill::{AutofillField, AutofillId};
use crate::element::{ElementId, Tree};
use crate::paint::{self, Lift};
use crate::text_input::{InputConfig, TextInputSlot};

/// Working lists, kept between calls. A host looks at the fields after every call into the app
/// while a form is open.
#[derive(Default)]
pub(super) struct Lists {
    order: PaintOrder,
    /// The text inputs the user can reach, in reading order.
    inputs: Vec<ElementId>,
}

/// A hinted field that can be filled now.
struct Fillable {
    input: TextInputSlot,
    /// The config as the keyboard is told it.
    config: InputConfig,
    bounds: [f32; 4],
}

impl App {
    /// Replaces the contents of `out` with the hinted fields that can be filled now, in reading
    /// order. There are none in the background. Otherwise a field can be filled when it
    ///
    /// - has a [hint](InputConfig::autofill) that [fits](crate::AutofillHint::fits) it and a live
    ///   buffer,
    /// - has a size, is not wholly outside the window, and is not hidden, faded out or folded away,
    /// - is not behind a shown [modal](crate::Semantics::modal) element,
    /// - is not [disabled](crate::Semantics::disabled) and its [enabled
    ///   value](crate::BuildCx::bind_enabled) does not read false,
    /// - is not [read-only](InputConfig::read_only).
    ///
    /// Only the modal mark counts, not what is painted over a field. An app that draws a lock or a
    /// sheet of its own must mark it modal, or a fill and an accessibility service reach the form
    /// behind it.
    ///
    /// A field scrolled out of view counts, since the keyboard often pushes the password field out.
    /// The answer holds no text and nothing measured from a secret's text.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn autofill_fields(&mut self, out: &mut Vec<AutofillField>) {
        out.clear();
        // Taken out while the fields' configs, which are app code, run.
        let mut lists = std::mem::take(&mut self.autofill_lists);
        self.reachable_inputs(&mut lists);
        let focus = self.focused_element();
        for &e in &lists.inputs {
            let Some(field) = self.fillable(e) else {
                continue;
            };
            let (Some(hint), Some(id)) = (field.config.autofill, self.autofill_id(e)) else {
                continue;
            };
            out.push(AutofillField {
                id,
                hint,
                bounds: field.bounds,
                config: field.config,
                focused: focus == Some(e),
            });
        }
        self.autofill_lists = lists;
    }

    /// Replaces the text of the field `id` names with `text`. Returns whether any text went in. A
    /// frame is wanted then.
    ///
    /// Changes nothing when no field has the id, when the field cannot be filled now (see
    /// [`App::autofill_fields`]), and when `text` is empty or its [edit filter](crate::EditFilter)
    /// refuses all of it. A service therefore cannot clear a field.
    ///
    /// The buffer of a secret field is made secret before the text goes in. The caller wipes
    /// `text`. The focus stays where it is, no Enter action runs and a masked secret stays masked.
    /// The effects the fill wakes run before this returns.
    ///
    /// # Panics
    ///
    /// When the field's edit filter panics, with the text unchanged, or when an effect does.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn autofill(&mut self, id: AutofillId, text: &str) -> bool {
        let Some((e, input)) = self.field_to_fill(id) else {
            return false;
        };
        if text.is_empty() {
            return false;
        }
        let filled = Cell::new(false);
        let ran = catch_unwind(AssertUnwindSafe(|| {
            self.secure_buffer(&input);
            self.filter_outside_text(e, &input, text, whole_text, |kept| {
                if !kept.is_empty() {
                    let buffer = input.buffer;
                    let wrote = self
                        .rt
                        .enter(|| buffer.try_update(|b| b.set_text(kept)).is_some());
                    filled.set(wrote);
                }
            });
        }));
        self.run_then_wipe(|app| {
            app.flush_then_finish(ran);
            if filled.get() {
                app.note_filled(e, &input);
            }
        });
        filled.get()
    }

    fn field_to_fill(&mut self, id: AutofillId) -> Option<(ElementId, TextInputSlot)> {
        let mut lists = std::mem::take(&mut self.autofill_lists);
        self.reachable_inputs(&mut lists);
        let named = {
            let tree = self.tree.borrow();
            let id_of = |e| tree.autofill.get(&e)?.id;
            lists.inputs.iter().copied().find(|&e| id_of(e) == Some(id))
        };
        self.autofill_lists = lists;
        let e = named?;
        self.fillable(e).map(|field| (e, field.input))
    }

    /// Writes the text inputs that are [shown](accessibility::reachable_inputs) and not behind a
    /// modal element to `lists.inputs`. None in the background.
    fn reachable_inputs(&self, lists: &mut Lists) {
        lists.inputs.clear();
        if self.rt.enter(|| self.outbox.in_foreground()) {
            let tree = self.tree.borrow();
            accessibility::reachable_inputs(&tree, &mut lists.order, &mut lists.inputs);
        }
    }

    /// What a fill of the [reachable](App::reachable_inputs) input `e` needs, or `None` when it
    /// cannot be filled. The config and the enabled value may run app code, so they are read with
    /// no borrow held.
    fn fillable(&self, e: ElementId) -> Option<Fillable> {
        let input = self.input_of(e)?;
        let config = self.keyboard_config(&input);
        // `keyboard_config` leaves out a hint that does not fit.
        if config.autofill.is_none() || config.read_only || !self.activation_open(e) {
            return None;
        }
        let tree = self.tree.borrow();
        if accessibility::disabled(tree.elements.get(e)?) {
            return None;
        }
        let scale = tree.scale;
        let px = |len: u32| len as f32;
        let window = (px(self.viewport.0) / scale, px(self.viewport.1) / scale);
        let [x, y, w, h] = reachable_box(&tree, e, window)?.map(|dp| dp * scale);
        let bounds = if config.kind.holds_secret(false) {
            [0.0, y, px(self.viewport.0), h]
        } else {
            [x, y, w, h]
        };
        Some(Fillable {
            input,
            config,
            bounds,
        })
    }

    /// `e`'s autofill id, made on first use.
    fn autofill_id(&self, e: ElementId) -> Option<AutofillId> {
        let mut tree = self.tree.borrow_mut();
        let slot = tree.autofill.entry(e).or_default();
        if slot.id.is_none() {
            slot.id = AutofillId::next();
        }
        slot.id
    }

    /// Records the text after a fill and its flush, whose effects may have changed it again.
    fn note_filled(&self, e: ElementId, input: &TextInputSlot) {
        let filled = self.tree.borrow().autofill.get(&e).and_then(|s| s.filled);
        let Some(filled) = filled else { return };
        let buffer = input.buffer;
        self.rt.enter(|| {
            let revision = crate::reactive::untrack(|| buffer.try_with(EditBuffer::revision));
            filled.try_set(revision);
        });
        self.flush();
    }
}

fn whole_text(b: &EditBuffer) -> Range<usize> {
    0..b.text().len()
}

/// `e`'s laid-out box in window dp as `[x, y, width, height]`, or `None` when the user could not
/// bring it into view: it has no size, is cut off by a clip that does not scroll, or is outside
/// `window` (a size in dp).
///
/// Inside a scroller the element can be scrolled into view, so from there up the scroller's own box
/// has to pass.
fn reachable_box(tree: &Tree, e: ElementId, window: (f32, f32)) -> Option<[f32; 4]> {
    let mut cur = tree.elements.get(e)?;
    let own = tree.layout.frame(cur.node);
    let has_size = |w: f32, h: f32| w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite();
    if !has_size(own.w, own.h) {
        return None;
    }
    let mut lift = Lift::SELF;
    // The box that has to show, in the local dp of `cur`: the field's, then a scroller's.
    let mut shown = (0.0, 0.0, own.w, own.h);
    // An on-top element is painted without the clips around it.
    let mut unclipped = false;
    // `Tree::set_children` refuses cycles. The bound is a second guard.
    for _ in 0..=tree.elements.len() {
        let at = tree.layout.frame(cur.node);
        let Some(parent) = cur.parent.and_then(|id| tree.elements.get(id)) else {
            let on_window = (shown.0 + at.x, shown.1 + at.y, shown.2, shown.3);
            let (w, h) = (lift.k * own.w, lift.k * own.h);
            let (x, y) = (lift.at.0 + at.x, lift.at.1 + at.y);
            let seen = has_size(w, h)
                && x.is_finite()
                && y.is_finite()
                && !paint::outside(on_window, (0.0, 0.0, window.0, window.1));
            return seen.then_some([x, y, w, h]);
        };
        let size = tree.layout.frame(parent.node);
        let step = Lift::SELF.up((at.x, at.y), (size.w, size.h), &parent.transform);
        lift = lift.up((at.x, at.y), (size.w, size.h), &parent.transform);
        shown = (
            step.at.0 + step.k * shown.0,
            step.at.1 + step.k * shown.1,
            step.k * shown.2,
            step.k * shown.3,
        );
        unclipped |= cur.on_top;
        if !unclipped && parent.rare.on_reveal.is_some() {
            if !has_size(size.w, size.h) {
                return None;
            }
            shown = (0.0, 0.0, size.w, size.h);
        } else if !unclipped
            && parent.visual.clip
            && paint::outside(shown, (0.0, 0.0, size.w, size.h))
        {
            return None;
        }
        cur = parent;
    }
    None
}
