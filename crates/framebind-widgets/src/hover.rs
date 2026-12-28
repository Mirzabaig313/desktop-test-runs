//! The hover state of the widgets that can be tapped: a strength from 0 to 1 that fades in and out
//! with the pointer, and the colours made from it.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Easing, ElementId, Rgba, Signal, Ticker, app_local, signal, ticker, untrack,
};

use crate::material::Surface;
use crate::theme::{ColorRole, Colors};

const FADE_MS: f32 = 120.0;

#[derive(Clone, Copy)]
pub(crate) struct Hover {
    strength: Signal<f32>,
}

impl Hover {
    /// Call it in the widget's build, as the signal lives as long as the widget.
    pub(crate) fn new() -> Self {
        Hover {
            strength: signal(0.0),
        }
    }

    /// Follows the pointer over `e` and always shows it. An element has one hover handler, and this
    /// takes it.
    pub(crate) fn follow(self, cx: &mut BuildCx, e: ElementId) {
        self.follow_while(cx, e, || true);
    }

    /// Follows the pointer over `e` and shows it while `shows` reads true. The core reports hovers
    /// of disabled elements too. While `shows` is false the strength jumps without drawing frames,
    /// and so is right once `shows` turns true.
    pub(crate) fn follow_while(
        self,
        cx: &mut BuildCx,
        e: ElementId,
        shows: impl Fn() -> bool + 'static,
    ) {
        let strength = self.strength;
        cx.on_hover_change(e, move |over| {
            let (fades, to) = (app_local::<Fades>(), if over { 1.0 } else { 0.0 });
            if untrack(&shows) {
                fades.start(e, strength, to);
            } else {
                fades.stop(e);
                strength.set(to);
            }
        });
    }

    /// The strength from 0 to 1, or 0 while `shows` is false. It subscribes only while `shows` is
    /// true.
    pub(crate) fn strength(self, shows: bool) -> f32 {
        if shows { self.strength.get() } else { 0.0 }
    }
}

/// A strength on its way to 0 or 1.
struct Fade {
    element: ElementId,
    strength: Signal<f32>,
    from: f32,
    to: f32,
    elapsed_ms: f32,
}

impl Fade {
    /// Returns the strength after `dt_ms` and whether it has arrived.
    fn step(&mut self, dt_ms: f32) -> (f32, bool) {
        self.elapsed_ms += dt_ms;
        let eased = Easing::EaseOut.ease(self.elapsed_ms / FADE_MS);
        if eased >= 1.0 {
            return (self.to, true);
        }
        (self.from + (self.to - self.from) * eased, false)
    }
}

/// The moving strengths of an app and the ticker that steps them. The pointer is over one widget at
/// a time, so one shared ticker is cheaper than a tween per widget.
struct Fades {
    moving: Rc<RefCell<Vec<Fade>>>,
    ticker: Ticker,
}

impl Default for Fades {
    fn default() -> Self {
        let moving: Rc<RefCell<Vec<Fade>>> = Rc::default();
        let stepped = Rc::clone(&moving);
        Fades {
            moving,
            ticker: ticker(move |dt_ms| step_all(&stepped, dt_ms)),
        }
    }
}

impl Fades {
    /// Moves `strength` to `to` from where it is, replacing a move in progress.
    fn start(&self, element: ElementId, strength: Signal<f32>, to: f32) {
        let fade = Fade {
            element,
            strength,
            from: strength.get_untracked(),
            to,
            elapsed_ms: 0.0,
        };
        self.stop(element);
        self.moving.borrow_mut().push(fade);
        self.ticker.start();
    }

    /// Ends the move of `element` where it is.
    fn stop(&self, element: ElementId) {
        self.moving
            .borrow_mut()
            .retain(|fade| fade.element != element);
    }
}

/// Steps every strength and drops those that have arrived or whose widget is gone. Returns whether
/// any is left. The list is not borrowed while a signal is written.
fn step_all(moving: &RefCell<Vec<Fade>>, dt_ms: f32) -> bool {
    let mut at = 0;
    loop {
        let mut fades = moving.borrow_mut();
        let Some(fade) = fades.get_mut(at) else {
            return !fades.is_empty();
        };
        let strength = fade.strength;
        let (value, arrived) = fade.step(dt_ms);
        if arrived || !strength.is_alive() {
            fades.swap_remove(at);
        } else {
            at += 1;
        }
        drop(fades);
        // `None` when the widget is gone.
        let _ = strength.try_set(value);
    }
}

/// Mixes `rest` and `to` by `strength`. No fill at strength 0 stays no fill.
pub(crate) fn blended(rest: Option<Rgba>, to: Rgba, strength: f32) -> Option<Rgba> {
    if strength <= 0.0 {
        return rest;
    }
    if strength >= 1.0 {
        return Some(to);
    }
    let from = rest.unwrap_or(Rgba(0, 0, 0, 0));
    let (a, b) = (1.0 - strength, strength);
    Some(weighted((from, a), (to, b)))
}

/// The hover fill of a control for which the look has no hover colour.
pub(crate) fn half_way(rest: Option<Rgba>, pressed: Rgba) -> Rgba {
    blended(rest, pressed, 0.5).unwrap_or(pressed)
}

/// The hover fill of a quiet control that rests on `rest`: `Hover` over the resting fill. On `Fill`
/// it goes half way to the pressed fill, because a look may draw `Hover` in `Fill`'s own colour or
/// stronger than its press.
pub(crate) fn quiet_hover(c: &Colors, rest: ColorRole, pressed: Rgba) -> Rgba {
    let under = Some(c.get(rest));
    if rest == ColorRole::Fill {
        half_way(under, pressed)
    } else {
        over(c.hover, under)
    }
}

/// The surface of a floating control while it is pressed or under the pointer.
///
/// A press lays `Hover` over glass twice. A look's `FillPressed` may be opaque and would hide the
/// glass.
pub(crate) fn touched(surface: Surface, c: &Colors, pressed: bool, hover: f32) -> Surface {
    match (surface, pressed) {
        (Surface::Glass(_), _) => {
            let top = Rgba(c.hover.0, c.hover.1, c.hover.2, c.hover.3.min(MAX_ON_GLASS));
            if pressed {
                surface.overlaid(over(top, Some(top)), 1.0)
            } else {
                surface.overlaid(top, hover)
            }
        }
        (Surface::Plain(..), true) => surface.overlaid(c.fill_pressed, 1.0),
        (Surface::Plain(..), false) => surface.overlaid(c.hover, hover),
    }
}

/// The highest alpha of a hover over glass (0.4), which keeps the glass see-through under a look
/// with an opaque `Hover`.
const MAX_ON_GLASS: u8 = 102;

/// `top` painted over `under`, as one colour.
pub(crate) fn over(top: Rgba, under: Option<Rgba>) -> Rgba {
    match under {
        Some(under) if top.3 < u8::MAX => {
            let rest = 1.0 - f32::from(top.3) / 255.0;
            weighted((top, 1.0), (under, rest))
        }
        _ => top,
    }
}

/// The weighted sum of two colours in linear light with premultiplied alpha, as the renderer
/// blends. A transparent colour then adds no tint of its own.
fn weighted((a, wa): (Rgba, f32), (b, wb): (Rgba, f32)) -> Rgba {
    let (alpha_a, alpha_b) = (f32::from(a.3) * wa, f32::from(b.3) * wb);
    let alpha = alpha_a + alpha_b;
    if alpha <= 0.0 {
        return Rgba(0, 0, 0, 0);
    }
    let mix = |x: u8, y: u8| encoded((linear(x) * alpha_a + linear(y) * alpha_b) / alpha);
    Rgba(
        mix(a.0, b.0),
        mix(a.1, b.1),
        mix(a.2, b.2),
        alpha.round() as u8,
    )
}

fn linear(channel: u8) -> f32 {
    to_light(f32::from(channel) / 255.0)
}

/// From an sRGB value to linear light, both 0 to 1.
pub(crate) fn to_light(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encoded(light: f32) -> u8 {
    (to_srgb(light) * 255.0).round() as u8
}

/// From linear light to an sRGB value, both 0 to 1.
pub(crate) fn to_srgb(light: f32) -> f32 {
    if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}
