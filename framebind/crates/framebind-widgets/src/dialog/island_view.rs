//! The island motion as the dialog draws it: the [`Morph`] in a signal that a ticker steps, the
//! canvas that draws the scrim and the shape while the island moves, and the signals that the
//! scrim, the card, the shield and the actions follow.
//!
//! On each frame of the motion the ticker writes the morph in place (`Signal::update`). Only the
//! canvas reads it, and the card's opacity binding while the content fades. `settled`, the
//! actions' latch and the fade flag are written only on the step at which they change, so the
//! scrim's and the card's own looks, the shield and the buttons re-run only then. Open and at
//! rest, the canvas draws nothing, and the scrim and the card draw their own look.
//!
//! The canvas draws the moving shape in the sheet material's solid fill, so a card whose sheet is
//! glass is solid while it moves and turns to glass when it settles: a visible change at that step.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Edges, ElementId, LayoutFrame, PaintRect, Painter, ShadowStyle, Signal, SpringConfig,
    Ticker, signal, ticker, untrack,
};

use super::inset;
use super::island::{Geometry, Morph, scrim_alpha, shape_alpha};
use super::motion::MIN_OPACITY;
use crate::containers::hidden;
use crate::look::{ThemeSource, theme_source};
use crate::theme::faded;

/// How many steps in a row the island takes with no laid-out box before it skips to the end of
/// its motion, as `reduce_motion` does. A dialog opened from a pointer handler takes one step
/// before its first layout, and the bound leaves room above that one. A dialog whose box is laid
/// out 0 by 0 never gets a box (core tells no "laid out, and empty" from "not laid out"), and
/// without this bound its motion asks for frames for ever.
const MAX_STEPS_WITHOUT_BOX: u32 = 4;

/// The island's state, and the signals the dialog's parts follow.
pub(super) struct Island {
    /// The morph, written in place on every step.
    morph: Signal<Morph>,
    /// Open and at rest: the scrim and the card draw their own look, and the canvas nothing.
    pub(super) settled: Signal<bool>,
    /// Whether the actions are enabled ([`Morph::actions_enabled`]).
    pub(super) actions_enabled: Signal<bool>,
    /// Whether the content fades, so that the card's opacity follows the morph.
    fading: Signal<bool>,
    /// True from the moment a close starts until the dialog is open again or gone: the dialog
    /// is on screen but no longer the user's.
    pub(super) leaving: Signal<bool>,
    /// Counts the exits that ended, so what shows the dialog drops it.
    pub(super) gone: Signal<u32>,
    /// The steps in a row of this motion taken with no laid-out box.
    steps_without_box: Cell<u32>,
}

/// The laid-out card and the settings the island's geometry is made from.
#[derive(Clone, Copy)]
struct GeometryInputs {
    /// The box round the card. Its parent and the canvas share the dialog's top-left corner,
    /// so this frame is in the canvas's coordinates.
    card: Signal<LayoutFrame>,
    safe_area: Signal<Edges>,
    /// Physical px per dp.
    scale: Signal<f32>,
    /// Where the overlay level's corner radius, which the shape ends at, comes from.
    source: ThemeSource,
}

impl GeometryInputs {
    /// The geometry of a step in the dialog's box `dialog`, read untracked, or `None` while that
    /// box is not laid out (zero, or not finite). Before the first layout the dialog's box and
    /// the card's are zero, so a pill at the box's corner has a gap of only the safe area's top
    /// plus the pill's gap, which can pass the gap rule: such a step must not set the latch or
    /// settle the spring ([`Morph::step_before_layout`]).
    fn geometry(&self, dialog: Signal<LayoutFrame>) -> Option<Geometry> {
        untrack(|| {
            let dialog = dialog.get();
            let laid_out =
                dialog.w.is_finite() && dialog.h.is_finite() && (dialog.w > 0.0 || dialog.h > 0.0);
            laid_out.then(|| {
                let card = self.card.get();
                Geometry::new(dialog.w, self.safe_area.get(), card, self.scale.get())
                    .with_card_radius(self.source.get().levels.overlay.radius)
            })
        })
    }
}

/// Writes `value` to `s` when it differs from what `s` holds.
fn write_changed(s: Signal<bool>, value: bool) {
    if s.get_untracked() != value {
        s.update(|v| *v = value);
    }
}

impl Island {
    /// A closed island whose shape moves on `spring`.
    pub(super) fn new(spring: SpringConfig) -> Rc<Island> {
        Rc::new(Island {
            morph: signal(Morph::with_spring(spring)),
            settled: signal(false),
            actions_enabled: signal(false),
            fading: signal(false),
            leaving: signal(false),
            gone: signal(0),
            steps_without_box: Cell::new(0),
        })
    }

    /// Whether the dialog is on screen: open, or still on its way out.
    pub(super) fn is_on_screen(&self) -> bool {
        untrack(|| self.morph.with(Morph::is_on_screen))
    }

    /// Starts opening from where the shape is. With `reduce_motion` it is open and at rest at
    /// once.
    pub(super) fn open(&self, reduce_motion: bool, ticker: Ticker) {
        write_changed(self.leaving, false);
        self.steps_without_box.set(0);
        self.morph.update(|m| m.open(reduce_motion));
        self.run(ticker);
    }

    /// Starts closing from where the shape is. With `reduce_motion` it is gone at once.
    pub(super) fn close(&self, reduce_motion: bool, ticker: Ticker) {
        write_changed(self.leaving, true);
        self.steps_without_box.set(0);
        self.morph.update(|m| m.close(reduce_motion));
        self.run(ticker);
    }

    /// Ends an exit at once: another dialog is open. It does nothing for a dialog that is not
    /// on its way out.
    pub(super) fn end_exit(&self, ticker: Ticker) {
        if !untrack(|| self.morph.with(Morph::is_leaving)) {
            return;
        }
        ticker.stop();
        self.morph.update(|m| {
            m.end_exit();
        });
        self.sync_flags();
        self.gone.update(|n| *n += 1);
    }

    /// Runs the ticker while the morph moves and stops it otherwise, then writes the signals
    /// that changed.
    fn run(&self, ticker: Ticker) {
        if untrack(|| self.morph.with(Morph::is_moving)) {
            ticker.start();
        } else {
            ticker.stop();
        }
        self.sync_flags();
    }

    /// Steps the morph `dt_ms` on in the dialog's box `dialog`: false once it rests or is gone.
    /// After [`MAX_STEPS_WITHOUT_BOX`] steps in a row with no laid-out box it skips to the end.
    fn step(&self, dt_ms: f32, inputs: &GeometryInputs, dialog: Signal<LayoutFrame>) -> bool {
        let geometry = inputs.geometry(dialog);
        let without_box = match geometry {
            Some(_) => 0,
            None => self.steps_without_box.get().saturating_add(1),
        };
        self.steps_without_box.set(without_box);
        let was_on_screen = self.is_on_screen();
        let mut moving = false;
        self.morph.update(|m| {
            moving = match &geometry {
                Some(geometry) => m.step(dt_ms, geometry),
                None if without_box > MAX_STEPS_WITHOUT_BOX => {
                    m.skip_to_end();
                    false
                }
                None => m.step_before_layout(dt_ms),
            }
        });
        self.sync_flags();
        if was_on_screen && !self.is_on_screen() {
            self.gone.update(|n| *n += 1);
        }
        moving
    }

    /// Writes `settled`, the latch and the fade flag where the morph changed them.
    fn sync_flags(&self) {
        let m = self.morph.get_untracked();
        write_changed(self.settled, m.is_settled());
        write_changed(self.actions_enabled, m.actions_enabled());
        write_changed(self.fading, m.is_fading());
    }

    /// The card's opacity while the island moves: the content's level, at least
    /// [`MIN_OPACITY`] so that the card's nodes stay in the accessibility tree. It reads the
    /// morph only while the content fades, so a step that only moves the shape does not re-run
    /// the card's binding; the fade flag changes whenever the level starts or stops changing.
    pub(super) fn content_opacity(&self) -> f32 {
        let level = if self.fading.get() {
            self.morph.with(Morph::content_level)
        } else {
            untrack(|| self.morph.with(Morph::content_level))
        };
        level.max(MIN_OPACITY)
    }

    /// Draws this frame's scrim and shape over the whole canvas, and nothing at rest. The shape
    /// is the card's surface with its raised shadow, faded in as it leaves the pill.
    fn paint(&self, p: &mut Painter<'_>, inputs: &GeometryInputs, source: ThemeSource) {
        let morph = self.morph.get();
        if morph.is_settled() || !morph.is_on_screen() {
            return;
        }
        let theme = source.get();
        let colors = theme.colors;
        let level = theme.levels.overlay;
        let (width, height) = p.size();
        let progress = morph.shape_progress();
        let scrim = faded(colors.scrim, scrim_alpha(progress));
        p.fill_rect(PaintRect::new(0.0, 0.0, width, height), [0.0; 4], scrim);
        // The density only judges settling, which the drawing does not need.
        let density = inputs.scale.get_untracked();
        let geometry = Geometry::new(width, inputs.safe_area.get(), inputs.card.get(), density)
            .with_card_radius(level.radius);
        let shape = geometry.shape(progress);
        let (rect, radius) = (shape.rect, shape.radius_dp);
        let rect = PaintRect::new(rect.x, rect.y, rect.w, rect.h);
        let alpha = shape_alpha(progress);
        if let Some(shadow) = level.shadow {
            let shadow = ShadowStyle::new(shadow.dy, shadow.blur, faded(shadow.color, alpha));
            p.shadow(rect, radius, shadow);
        }
        let (fill, border) = theme.materials.sheet.solid(&colors);
        p.fill_rect(rect, [radius; 4], faded(fill, alpha));
        if let Some((width, color)) = level.edge(&colors, border) {
            p.stroke_rect(rect, [radius; 4], width, faded(color, alpha));
        }
    }
}

/// The canvas that draws the island while it moves, laid out over the dialog's box as the
/// scrim is, taking no touch and hidden from accessibility services, and the ticker that steps
/// the island. `card_box` is the box round the card.
pub(super) fn build_canvas(
    cx: &mut BuildCx,
    island: &Rc<Island>,
    card_box: ElementId,
) -> (ElementId, Ticker) {
    let env = cx.env();
    let source = theme_source(cx);
    let inputs = GeometryInputs {
        card: cx.frame_signal(card_box),
        safe_area: env.safe_area,
        scale: env.scale,
        source,
    };
    let painted = Rc::clone(island);
    let canvas = cx.canvas(inset(0.0), move |p| painted.paint(p, &inputs, source));
    cx.set_pass_through(canvas, true);
    cx.bind_semantics(canvas, hidden);
    let dialog = cx.frame_signal(canvas);
    let stepper = Rc::clone(island);
    let driver = ticker(move |dt_ms| stepper.step(dt_ms, &inputs, dialog));
    (canvas, driver)
}
