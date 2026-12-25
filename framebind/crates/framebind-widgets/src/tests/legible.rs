//! Glass held to what a label can be read on, by its numbers. What it looks like in the tab bar is
//! tested on pixels in `framebind-look-glass/tests/tab_contrast.rs`.

use framebind_core::{GlassModel, GlassStyle, Rgba};

use crate::contrast_ratio;
use crate::legible::legible;
use crate::material::Surface;

const CLEAR: Rgba = Rgba(0, 0, 0, 0);
const WHITE: Rgba = Rgba(255, 255, 255, 255);

/// Glass that shows its backdrop as it is.
const PLAIN: [f32; 4] = GlassModel::IDENTITY.tone;

/// Glass that is a middle grey over black and over white: held, it ends a fifth from either.
const MILKY: [f32; 4] = [0.3, 0.4, 0.0, 1.0];

/// `tone` held for `ink` and `hover`.
fn held_tone(tone: [f32; 4], ink: Rgba, hover: Rgba) -> [f32; 4] {
    let mut style = GlassStyle::new(CLEAR, WHITE);
    (style.small.tone, style.large.tone) = (tone, tone);
    match legible(Surface::Glass(style), ink, hover) {
        Surface::Glass(style) => {
            assert_eq!(style.small, style.large, "one model in, one out");
            style.small.tone
        }
        plain @ Surface::Plain(..) => panic!("the glass is gone: {plain:?}"),
    }
}

fn grey(value: u8) -> Rgba {
    Rgba(value, value, value, 255)
}

/// The colour of `tone` over black and over white.
fn ends([q0, q1, q2, _]: [f32; 4]) -> [Rgba; 2] {
    [q0, q0 + q1 + q2].map(|c| grey((c.clamp(0.0, 1.0) * 255.0).round() as u8))
}

#[test]
fn every_grey_label_gets_its_better_side() {
    for value in 0..=255 {
        let ink = grey(value);
        let least = ends(held_tone(MILKY, ink, CLEAR))
            .map(|under| contrast_ratio(ink, under))
            .into_iter()
            .fold(f32::INFINITY, f32::min);
        // The two flat fills the glass can end on: a fifth from black and from white.
        let best = [51, 204]
            .map(|end| contrast_ratio(ink, grey(end)))
            .into_iter()
            .fold(0.0, f32::max);
        assert!(best >= 2.8, "grey {value}: {best}");
        // A little under the 3.1:1 asked, for the rounding to 8 bits here.
        assert!(least >= best.min(3.05) - 0.01, "grey {value}: {least}");
    }
}

#[test]
fn a_label_that_reads_on_neither_side_gets_a_flat_fill() {
    let ink = grey(118);
    let [over_black, over_white] = ends(held_tone(MILKY, ink, CLEAR));
    assert_eq!(over_black, over_white);
    let ratio = contrast_ratio(ink, over_black);
    assert!((2.8..3.1).contains(&ratio), "{ratio}");
}

/// Glass so steep that it is black over some of the backdrops asked and white over the rest: a middle
/// grey reads on both, and not on the greys the glass is over a page between them.
#[test]
fn glass_is_held_to_one_side_of_the_label() {
    let ink = grey(118);
    let held = held_tone([-21.62, 40.0, 0.0, 0.0], ink, CLEAR);
    let darker = ends(held).map(|under| under.0 < ink.0);
    assert_eq!(darker[0], darker[1], "{held:?}");
}

#[test]
fn a_hover_that_hides_the_label_costs_no_glass() {
    let at_rest = held_tone(PLAIN, WHITE, CLEAR);
    assert_eq!(held_tone(PLAIN, WHITE, WHITE), at_rest);
    let see_through = Rgba(255, 255, 255, 40);
    assert_ne!(
        held_tone(PLAIN, WHITE, see_through),
        at_rest,
        "one it can be read on is asked for"
    );
}

#[test]
fn a_label_that_reads_leaves_the_glass_as_it_is() {
    let dim = PLAIN.map(|q| q * 0.3);
    assert_eq!(held_tone(dim, WHITE, CLEAR), dim);
}
