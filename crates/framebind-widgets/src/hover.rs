//! The hover state of every widget that can be tapped: a strength that goes from 0 to 1 over
//! 120 ms when the pointer comes over the widget and back when it leaves, and the colours a widget
//! makes from it. A widget keeps one [`Hover`], reads [`Hover::strength`] in its bindings, and
//! draws its pressed fill in place of the hover one while it is pressed.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Easing, ElementId, Rgba, Signal, Ticker, app_local, signal, ticker, untrack,
};

use crate::material::Surface;
use crate::theme::{ColorRole, Colors};

/// How long a hover fill takes to appear, and to go.
const FADE_MS: f32 = 120.0;

/// How strongly one widget shows that the pointer is over it.
#[derive(Clone, Copy)]
pub(crate) struct Hover {
    strength: Signal<f32>,
}

impl Hover {
    /// A widget with no pointer over it. Made in the widget's build, as its signal lives as long
    /// as the widget.
    pub(crate) fn new() -> Self {
        Hover {
            strength: signal(0.0),
        }
    }

    /// Follows the pointer over `e`, which always shows it. An element has one hover handler, so
    /// this is its only one.
    pub(crate) fn follow(self, cx: &mut BuildCx, e: ElementId) {
        self.follow_while(cx, e, || true);
    }

    /// Follows the pointer over `e`, which shows it while `shows` reads true: an enabled widget with
    /// something to run, and no part whose fill is its state. The core calls the handler of a
    /// disabled element too. While `shows` is false the strength moves at once, with no frames
    /// drawn for a change that is not seen, and is right when `shows` turns true.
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

    /// The strength now, 0 to 1, and always 0 while `shows` is false (see
    /// [`Hover::follow_while`]). Subscribes the running binding while `shows` is true.
    pub(crate) fn strength(self, shows: bool) -> f32 {
        if shows { self.strength.get() } else { 0.0 }
    }
}

/// One strength on its way to 0 or 1.
struct Fade {
    /// The element the pointer came over or left, which names the move.
    element: ElementId,
    strength: Signal<f32>,
    from: f32,
    to: f32,
    elapsed_ms: f32,
}

impl Fade {
    /// The strength `dt_ms` later, and whether it has arrived.
    fn step(&mut self, dt_ms: f32) -> (f32, bool) {
        self.elapsed_ms += dt_ms;
        let eased = Easing::EaseOut.ease(self.elapsed_ms / FADE_MS);
        if eased >= 1.0 {
            return (self.to, true);
        }
        (self.from + (self.to - self.from) * eased, false)
    }
}

/// The strengths moving in one app, and the ticker that steps them. One for the app and not a tween
/// in each widget: the pointer is over one widget at a time, so at most a few move, and a widget
/// on a phone, which no pointer hovers, pays for a signal and no more.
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
    /// Moves `element`'s `strength` to `to` from where it is, in place of a move it was on.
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

    /// Ends the move `element` is on, where it is.
    fn stop(&self, element: ElementId) {
        self.moving
            .borrow_mut()
            .retain(|fade| fade.element != element);
    }
}

/// Steps every strength in `moving` by `dt_ms` and drops those that have arrived or whose widget is
/// gone; true while one is left. The list is not borrowed while a signal is written.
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
        // `None` for a widget that is gone.
        let _ = strength.try_set(value);
    }
}

/// `rest` on its way to `to`: `rest` itself at `strength` 0 (no fill stays no fill), `to` itself at
/// 1, and in between the mix of the two as they look on any background.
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

/// The hover fill of a control that a look gives no hover colour for: half way from its resting
/// fill to its pressed one, so it differs from both.
pub(crate) fn half_way(rest: Option<Rgba>, pressed: Rgba) -> Rgba {
    blended(rest, pressed, 0.5).unwrap_or(pressed)
}

/// The hover fill of a quiet control that rests on `rest` and presses to `pressed`: `Hover` over the
/// resting fill, as `Hover` is a step up from a surface. One that rests on `Fill` goes half way to
/// its pressed fill: a look may draw `Hover` in `Fill`'s own colour, or so strong over it that the
/// hover would pass the press.
pub(crate) fn quiet_hover(c: &Colors, rest: ColorRole, pressed: Rgba) -> Rgba {
    let under = Some(c.get(rest));
    if rest == ColorRole::Fill {
        half_way(under, pressed)
    } else {
        over(c.hover, under)
    }
}

/// `surface`, a floating control's, as it is while the control is pressed or under the pointer at the
/// strength `hover`: `FillPressed` or `Hover` over what it is filled with.
///
/// Glass stays glass: a press lays `Hover` over it twice, since a look's `FillPressed` may be opaque,
/// which would leave a flat fill. Twice the hover is a clear step past it with any colour, and keeps the
/// square of what a hover keeps of the glass.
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

/// The highest alpha a hover is laid over glass at (0.4), so that a look's opaque `Hover` leaves the
/// glass see-through too. The Glass look's own lie under it.
const MAX_ON_GLASS: u8 = 102;

/// `top` painted over `under`, as one colour. A look's `Hover` may be see-through, and it is drawn
/// on the fill a control rests on.
pub(crate) fn over(top: Rgba, under: Option<Rgba>) -> Rgba {
    match under {
        Some(under) if top.3 < u8::MAX => {
            let rest = 1.0 - f32::from(top.3) / 255.0;
            weighted((top, 1.0), (under, rest))
        }
        _ => top,
    }
}

/// The sum of two colours, each times its weight, as the renderer blends: in linear light and with
/// the colours multiplied by their alpha. So a half mix is drawn half way between the two on any
/// background, and a clear colour adds no tint of its own.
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

/// An sRGB channel in linear light, 0 to 1.
fn linear(channel: u8) -> f32 {
    to_light(f32::from(channel) / 255.0)
}

/// An sRGB value of 0 to 1 in linear light.
pub(crate) fn to_light(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB channel of `light`, 0 to 1: the inverse of [`linear`].
fn encoded(light: f32) -> u8 {
    (to_srgb(light) * 255.0).round() as u8
}

/// The sRGB value of `light`, both 0 to 1: the inverse of [`to_light`].
pub(crate) fn to_srgb(light: f32) -> f32 {
    if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}
