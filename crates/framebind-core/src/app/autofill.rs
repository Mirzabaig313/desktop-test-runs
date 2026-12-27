//! Autofill on the app: which hinted fields can be filled now ([`App::autofill_fields`]), and the
//! fill of one ([`App::autofill`]). One rule decides both, and it runs each time: a field that
//! was listed and has since been hidden or disabled, or is behind a modal element now, takes no fill.
//!
//! The text comes from another program, the user's autofill service, so it goes through the
//! field's edit filter as a paste does. A refusal says nothing about the text and logs nothing.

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

/// The lists a look at the fields works in, kept between looks: a host looks after every call
/// while a form is open, and that costs no heap operation once they have room.
#[derive(Default)]
pub(super) struct Lists {
    order: PaintOrder,
    /// The text inputs the user could reach now, in reading order.
    inputs: Vec<ElementId>,
}

/// A hinted field that can be filled now.
struct Fillable {
    input: TextInputSlot,
    /// The config as the keyboard is told it, its hint one that fits.
    config: InputConfig,
    bounds: [f32; 4],
}

impl App {
    /// Writes the hinted fields that can be filled now to `out`, in reading order, in place of
    /// what it held. A field can be filled when the app is in the foreground and the field
    ///
    /// - has a [hint](InputConfig::autofill) that [fits](crate::AutofillHint::fits) it, and a
    ///   buffer that is alive;
    /// - is attached, with neither it nor an element around it hidden, faded out or, where it
    ///   clips, folded away; its box has a size and is not wholly outside the window;
    /// - is not behind a shown [modal](crate::Semantics::modal) element. Only that mark counts, not
    ///   what is painted over the field: an app that draws a lock or a sheet of its own marks it
    ///   modal, or a fill, and an accessibility service, reaches the form behind it;
    /// - is not [disabled](crate::Semantics::disabled), and its
    ///   [enabled value](crate::BuildCx::bind_enabled) reads true or it has none;
    /// - is not [read-only](InputConfig::read_only).
    ///
    /// A field scrolled out of view counts: the keyboard often pushes the password field out.
    /// The answer holds no text and nothing measured from a secret's text. It allocates nothing
    /// once `out` and the app's own lists have room.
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

    /// Fills the field `id` names with `text`, in place of all its text, as the user's autofill
    /// service asked. True when the text, or what the field's [edit filter](crate::EditFilter)
    /// left of it, went in; then a frame is wanted.
    ///
    /// Refused, with nothing changed: an id no field has (a field that has gone among them), a
    /// field that cannot be filled now ([`App::autofill_fields`]), an empty text, and a text the
    /// filter leaves nothing of, so a service cannot clear a field.
    ///
    /// A field of a secret kind has a secret buffer before the text goes in, so its bytes are
    /// wiped as every secret's are; the caller wipes `text`. The focus stays where it is, no
    /// Enter action runs and a masked secret stays masked. The keyboard restarts when the field
    /// has the focus, since its idea of the text is wrong. Like [`App::paste`], the effects the
    /// fill wakes run before this returns.
    ///
    /// # Panics
    ///
    /// When the field's edit filter panics (after the flush; the text is as it was), or re-raises
    /// the first panic of an effect the flush ran.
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

    /// The field `id` names, if it can be filled now.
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
    /// modal element to `lists.inputs`; none in the background.
    fn reachable_inputs(&self, lists: &mut Lists) {
        lists.inputs.clear();
        if self.rt.enter(|| self.outbox.in_foreground()) {
            let tree = self.tree.borrow();
            accessibility::reachable_inputs(&tree, &mut lists.order, &mut lists.inputs);
        }
    }

    /// What a fill of the [reachable](App::reachable_inputs) input `e` needs, or `None` when it
    /// cannot be filled. Its config and its enabled value are read with no borrow held: both may
    /// run app code.
    fn fillable(&self, e: ElementId) -> Option<Fillable> {
        let input = self.input_of(e)?;
        let config = self.keyboard_config(&input);
        // `for_keyboard` left out a hint that does not fit.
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

    /// `e`'s autofill id, given now if it has none.
    fn autofill_id(&self, e: ElementId) -> Option<AutofillId> {
        let mut tree = self.tree.borrow_mut();
        let slot = tree.autofill.entry(e).or_default();
        if slot.id.is_none() {
            slot.id = AutofillId::next();
        }
        slot.id
    }

    /// After a fill of `e` and its flush, in which an effect may have changed the text again (a
    /// one-line field's line breaks become spaces): what the text is now is what was filled.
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

/// All of the buffer's text: what a fill replaces.
fn whole_text(b: &EditBuffer) -> Range<usize> {
    0..b.text().len()
}

/// `e`'s laid-out box in window dp, `[x, y, width, height]`, or `None` when the user could not
/// bring it into view: it has no size, an element around it that clips and does not scroll cuts
/// it off wholly (a folded section), or it is wholly outside `window` (a size in dp). Inside a
/// scroller ([`on_reveal`](crate::BuildCx::on_reveal)) it can be scrolled into view, so from there
/// up the scroller's own box has to pass.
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
    // `Tree::set_children` refuses cycles; the bound is a second guard.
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
        if !unclipped && parent.on_reveal.is_some() {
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
