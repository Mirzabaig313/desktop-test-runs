//! The glass controls of the Glass home screen: the material choice and the Transparency slider
//! write the app's own glass, the percentage follows, "Default" gives the level back, the
//! display settings that stop glass disable them with a line that says why, and they rest.

use accesskit::Role;
use framebind_core::{GlassLevel, GlassMaterial, Scene, testing};

use super::accessibility::{is_chosen, labelled_value, one, tree};
use super::glass_pages::{phone_in, phone_sized};
use super::home_glass::{reads, tap_node};
use super::home_page::ops_until_rest;
use super::{FRAME_NS, Phone, SCALE, W};
use crate::Layout;
use crate::home_glass_control::percent;

/// A screen tall enough that the whole Glass home screen is in the accessibility tree.
const TALL_H: u32 = 9000;

/// A narrow window: 880 px at 2.75 px per dp, 320 dp.
const NARROW_W: u32 = 880;

fn glass_home() -> Phone {
    let mut p = phone_in(Layout::Glass, TALL_H);
    p.settle();
    p
}

#[test]
fn percent_reads_whole_percents() {
    assert_eq!(percent(0.0), "0 %");
    assert_eq!(percent(0.625), "63 %");
    assert_eq!(percent(1.0), "100 %");
    assert_eq!(percent(2.0), "100 %", "clamped");
}

#[test]
fn the_slider_is_one_named_slider() {
    let mut p = glass_home();
    one(&tree(&mut p.app), Role::Slider, "Transparency");
}

/// The sample's two floating glass buttons: one more on the counter, and a glass snackbar.
#[test]
fn the_sample_has_two_floating_buttons() {
    let mut p = glass_home();
    let g = p.g;
    let before = p.app.update(|| g.counter());
    tap_node(&mut p, Role::Button, "Count one more");
    assert_eq!(p.app.update(|| g.counter()), before + 1);
    tap_node(&mut p, Role::Button, "Show a glass snackbar");
    let shows = tree(&mut p.app)
        .nodes
        .iter()
        .any(|(_, n)| n.value() == Some("A glass snackbar"));
    assert!(shows, "the snackbar shows");
}

/// The box of the one node named `name`, in dp: x0, y0, x1, y1.
fn bounds_of(p: &mut Phone, name: &str) -> [f64; 4] {
    let u = tree(&mut p.app);
    let (_, n) = u
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
        .unwrap_or_else(|| panic!("{name} is in the tree"));
    let b = n.bounds().expect("bounds");
    [b.x0, b.y0, b.x1, b.y1]
}

/// The px box (x0, y0, x1, y1) of the smallest surface of `scene`, a glass or a filled quad (the
/// default look draws the bar and floating materials as fills), that holds the dp box `node`: the
/// surface a control is drawn on.
fn surface_around(scene: &Scene, node: [f64; 4]) -> [f32; 4] {
    let [x0, y0, x1, y1] = node.map(|v| v as f32 * SCALE);
    let inst = testing::instances(scene);
    let glass = inst.glass.iter().map(|g| g.bounds);
    let quads = inst.quads.iter().map(|q| q.bounds);
    glass
        .chain(quads)
        .map(|[x, y, w, h]| [x, y, x + w, y + h])
        .filter(|b| b[0] <= x0 + 0.5 && b[1] <= y0 + 0.5 && b[2] >= x1 - 0.5 && b[3] >= y1 - 0.5)
        .min_by(|a, b| area(a).total_cmp(&area(b)))
        .expect("a surface holds the node")
}

fn area(b: &[f32; 4]) -> f32 {
    (b[2] - b[0]) * (b[3] - b[1])
}

/// Whether the px box `outer` holds `inner` whole.
fn holds(outer: &[f32; 4], inner: &[f32; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

/// Whether two px boxes (x0, y0, x1, y1) share any area.
fn meet(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The floating buttons lie over the colours: the glass bar hugs its words, so its surface meets
/// neither button's, in a phone's width (392 dp) and in a narrow window (320 dp). In the phone's
/// width no glyph of the sample's two lines lies under a button either; in the narrow window the
/// box of the second line's last digit reaches 1 px under the first button, so the text half holds
/// at a phone's width only.
#[test]
fn floating_buttons_leave_bar_and_text_clear() {
    for width in [W, NARROW_W] {
        let mut p = phone_sized(Layout::Glass, width, TALL_H);
        let scene = p.settle();
        let bar = surface_around(&scene, bounds_of(&mut p, "A glass bar"));
        let glyphs = testing::instances(&scene).glyphs;
        for name in ["Count one more", "Show a glass snackbar"] {
            let button = surface_around(&scene, bounds_of(&mut p, name));
            assert!(
                !meet(&bar, &button),
                "{width} px: the bar {bar:?} meets {name}'s {button:?}"
            );
            if width != W {
                continue;
            }
            // The button's own icon is a glyph inside it; a line's glyph only meets it.
            let under = glyphs.iter().find(|g| {
                let [x, y, w, h] = g.bounds;
                let glyph = [x, y, x + w, y + h];
                meet(&glyph, &button) && !holds(&button, &glyph)
            });
            assert!(
                under.is_none(),
                "{width} px: a glyph lies under {name}: {:?}",
                under.map(|g| g.bounds)
            );
        }
    }
}

#[test]
fn transparency_writes_the_level_and_shows_it() {
    let mut p = glass_home();
    let g = p.g;
    let start = p.app.update(|| g.transparency());
    labelled_value(&tree(&mut p.app), &percent(start));
    p.app.update(|| g.set_transparency(1.0));
    p.settle();
    let level = p.app.update(|| g.env.glass_level.get_untracked());
    assert_eq!(level, GlassLevel::CLEAR, "100 % is the clearest end");
    labelled_value(&tree(&mut p.app), "100 %");
    p.app.update(|| g.set_transparency(0.0));
    let level = p.app.update(|| g.env.glass_level.get_untracked());
    assert_eq!(level, GlassLevel::TINTED, "0 % is the most tinted end");
}

#[test]
fn default_gives_the_level_back() {
    let mut p = glass_home();
    let g = p.g;
    p.app.update(|| g.set_transparency(1.0));
    p.settle();
    tap_node(&mut p, Role::Button, "Default");
    let (over, level) = p.app.update(|| {
        (
            g.env.glass_level_override.get_untracked(),
            g.env.glass_level.get_untracked(),
        )
    });
    assert_eq!((over, level), (None, GlassLevel::DEFAULT));
}

#[test]
fn material_choice_writes_the_apps_material() {
    let mut p = glass_home();
    let g = p.g;
    tap_node(&mut p, Role::RadioButton, "Blur");
    let material = p.app.update(|| g.env.glass_material.get_untracked());
    assert_eq!(material, GlassMaterial::Blur);
    assert_eq!(is_chosen(&tree(&mut p.app), "Blur"), Some(true));
    tap_node(&mut p, Role::RadioButton, "Clear");
    let material = p.app.update(|| g.env.glass_material.get_untracked());
    assert_eq!(material, GlassMaterial::Clear);
}

#[test]
fn reduce_transparency_disables_with_a_reason() {
    let mut p = glass_home();
    let g = p.g;
    let said = |p: &mut Phone| {
        reads(p)
            .iter()
            .any(|(_, n)| n.starts_with("Reduce Transparency is on"))
    };
    assert!(!said(&mut p), "no line while glass works");
    p.app.set_reduce_transparency(true);
    p.settle();
    assert!(said(&mut p), "the line says why");
    // A tap on a disabled choice writes nothing.
    tap_node(&mut p, Role::RadioButton, "Blur");
    let material = p.app.update(|| g.env.glass_material.get_untracked());
    assert_eq!(material, GlassMaterial::Regular);
    p.app.set_reduce_transparency(false);
    p.settle();
    assert!(!said(&mut p), "and goes again");
}

#[test]
fn equal_writes_change_nothing() {
    let mut p = glass_home();
    let g = p.g;
    p.app.update(|| {
        g.set_transparency(1.0 - GlassLevel::DEFAULT.fraction());
        g.choose_glass(0);
        g.reset_transparency();
    });
    p.now += FRAME_NS;
    assert!(p.app.frame(p.now).is_none(), "no write, so no frame");
}

#[test]
fn glass_controls_rest_after_use() {
    let mut p = glass_home();
    let g = p.g;
    tap_node(&mut p, Role::RadioButton, "Clear");
    p.app.update(|| g.set_transparency(0.8));
    p.settle();
    for _ in 0..3 {
        p.now += FRAME_NS;
        assert!(p.app.frame(p.now).is_none(), "no frame at rest");
    }
    assert_eq!(p.app.next_deadline_ns(), None, "no wake at rest");
}

/// The heap operations of one step of the Transparency slider and the frames it wants: the
/// level's write, the glass bindings that read it, the repaint of each glass surface, and the new
/// text of the percentage beside the slider. Pinned on 2026-12-22: 25 of them are the glass
/// ([`GLASS_STEP_OPS`]) and the other 282 the percentage's text, its shaping and layout. 325 since
/// the sample holds two floating glass buttons (2 more, in the glass part, now 27) and Home is in
/// a snackbar host (16 more, 2026-12-22). The 16 are the host's column around Home: the relayout
/// of the percentage's line passes through it four times, and each flex pass over a box with
/// children copies its list of children and makes its list of items (`flow` in
/// `framebind-layout`, 4 heap operations a pass). Measured on 2026-12-23: the host kept and its
/// two boxes taken out reads 308; its on-top strip, the strip itself and its read of the bars'
/// inset taken out one at a time read the same as with them. 324 since the sample's glass bar hugs
/// its words: 1 fewer, in the glass part (2026-12-23; the bar stretched again reads 325).
const SLIDER_STEP_OPS: u64 = 324;
/// What a step costs that leaves the percentage as it is: the level's write, the glass bindings
/// and the repaint of the glass surfaces alone (2026-12-22). 25 before the sample held two
/// floating glass buttons, whose glass bindings rerun too (2026-12-22). 26 since the sample's
/// glass bar hugs its words (2026-12-23; the bar stretched again reads 27).
const GLASS_STEP_OPS: u64 = 26;

#[test]
fn a_slider_step_costs_its_pinned_count() {
    let mut p = glass_home();
    let g = p.g;
    // A first step, so the override's first write and its bindings' first runs are not counted.
    p.app.update(|| g.set_transparency(0.40));
    p.settle();
    let ops = ops_until_rest(&mut p, |p| p.app.update(|| g.set_transparency(0.42)));
    assert_eq!(ops, SLIDER_STEP_OPS, "heap operations of one slider step");
    // A step of one level (1/255) that keeps the shown percentage (42 %): the glass alone.
    let glass = ops_until_rest(&mut p, |p| p.app.update(|| g.set_transparency(0.424)));
    assert_eq!(
        glass, GLASS_STEP_OPS,
        "heap operations of a step within one percent"
    );
}
