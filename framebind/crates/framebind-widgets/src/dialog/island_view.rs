//! The island motion as the dialog draws it: a ticker steps the [`Morph`], and a canvas draws the
//! scrim and the shape while it moves. At rest the canvas draws nothing, and the scrim and the card
//! draw themselves.
//!
//! The canvas draws the solid fill of the sheet material. A glass card turns to glass when it
//! settles.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Edges, ElementId, LayoutFrame, PaintRect, Painter, ShadowStyle, Signal, SpringConfig,
    Ticker, signal, ticker, untrack,
};

use super::island::{Geometry, Morph, scrim_alpha, shape_alpha};
use super::motion::MIN_OPACITY;
use crate::containers::{fill_parent, hidden};
use crate::look::{ThemeSource, theme_source};
use crate::theme::faded;

/// A step can come before the first layout. After this many without a box the motion skips to its
/// end: a dialog laid out 0 by 0 looks the same as one not laid out, and would ask for frames
/// forever.
const MAX_STEPS_WITHOUT_BOX: u32 = 4;

pub(super) struct Island {
    morph: Signal<Morph>,
    /// Open and at rest.
    pub(super) settled: Signal<bool>,
    pub(super) actions_enabled: Signal<bool>,
    /// Whether the content fades.
    fading: Signal<bool>,
    /// True from the start of a close until the dialog is open again or gone.
    pub(super) leaving: Signal<bool>,
    /// Counts the exits that ended.
    pub(super) gone: Signal<u32>,
    steps_without_box: Cell<u32>,
}

#[derive(Clone, Copy)]
struct GeometryInputs {
    /// The box around the card, in the canvas's coordinates: both start at the dialog's top left
    /// corner.
    card: Signal<LayoutFrame>,
    safe_area: Signal<Edges>,
    /// Physical pixels per dp.
    scale: Signal<f32>,
    source: ThemeSource,
}

impl GeometryInputs {
    /// The geometry in the box `dialog`, read untracked, or `None` before that box is laid out. All
    /// boxes are 0 then, and the content would wrongly count as covered.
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

/// Writes only a change, so that bindings do not run for nothing.
fn write_changed(s: Signal<bool>, value: bool) {
    if s.get_untracked() != value {
        s.update(|v| *v = value);
    }
}

impl Island {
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

    pub(super) fn is_on_screen(&self) -> bool {
        untrack(|| self.morph.with(Morph::is_on_screen))
    }

    pub(super) fn open(&self, reduce_motion: bool, ticker: Ticker) {
        write_changed(self.leaving, false);
        self.steps_without_box.set(0);
        self.morph.update(|m| m.open(reduce_motion));
        self.run(ticker);
    }

    pub(super) fn close(&self, reduce_motion: bool, ticker: Ticker) {
        write_changed(self.leaving, true);
        self.steps_without_box.set(0);
        self.morph.update(|m| m.close(reduce_motion));
        self.run(ticker);
    }

    /// Ends a running exit at once, because another dialog is open.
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

    fn run(&self, ticker: Ticker) {
        if untrack(|| self.morph.with(Morph::is_moving)) {
            ticker.start();
        } else {
            ticker.stop();
        }
        self.sync_flags();
    }

    /// Returns false once the morph rests or is gone.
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

    fn sync_flags(&self) {
        let m = self.morph.get_untracked();
        write_changed(self.settled, m.is_settled());
        write_changed(self.actions_enabled, m.actions_enabled());
        write_changed(self.fading, m.is_fading());
    }

    /// The card's opacity while the island moves. It subscribes to the morph only while the content
    /// fades, so steps that move only the shape do not run the card's binding.
    pub(super) fn content_opacity(&self) -> f32 {
        let level = if self.fading.get() {
            self.morph.with(Morph::content_level)
        } else {
            untrack(|| self.morph.with(Morph::content_level))
        };
        level.max(MIN_OPACITY)
    }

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
        // The density matters for settling only.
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

/// The canvas that draws the island and the ticker that steps it. `card_box` is the box around the
/// card.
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
    let canvas = cx.canvas(fill_parent(), move |p| painted.paint(p, &inputs, source));
    cx.set_pass_through(canvas, true);
    cx.bind_semantics(canvas, hidden);
    let dialog = cx.frame_signal(canvas);
    let stepper = Rc::clone(island);
    let driver = ticker(move |dt_ms| stepper.step(dt_ms, &inputs, dialog));
    (canvas, driver)
}
