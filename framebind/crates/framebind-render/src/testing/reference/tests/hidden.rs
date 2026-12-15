//! The hidden count: pixel writes that a later quad of alpha 1 at full coverage covers whole.
//! Only a quad hides what is under it (a glyph texel, a line or a shadow does not, even at
//! alpha 1); every kind of write can be hidden.

use super::*;
use crate::testing::reference::shaders::{shadow_flat_outputs, shadow_fs_main};
use crate::testing::reference::target::Target;

/// The hidden count of the scene `push` builds, drawn on `surface` with no atlas.
fn hidden_writes(surface: Size, push: impl FnOnce(&mut Scene)) -> u64 {
    hidden_writes_with(surface, &ReferenceAtlases::new(), push)
}

/// The hidden count of the scene `push` builds, drawn on `surface` sampling `atlases`.
fn hidden_writes_with(
    surface: Size,
    atlases: &ReferenceAtlases,
    push: impl FnOnce(&mut Scene),
) -> u64 {
    let mut s = Scene::default();
    push(&mut s);
    render(&s, BLACK, surface, atlases).hidden_writes
}

#[test]
fn a_later_opaque_write_hides_an_earlier_one() {
    let surface = Size { w: 10, h: 4 };
    // The second quad covers columns 4 to 7 of the first one's columns 0 to 7: 16 of 32 pixels.
    let half = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 4.0), WHITE));
        s.push_quad(quad(rect(4.0, 0.0, 4.0, 4.0), Rgba(200, 0, 0, 255)));
    });
    assert_eq!(half, 16);
    // The same two quads the other way round hide the small one: all 16 of its pixels.
    let small_first = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(4.0, 0.0, 4.0, 4.0), Rgba(200, 0, 0, 255)));
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 4.0), WHITE));
    });
    assert_eq!(small_first, 16);
    // Three layers on one area: the bottom two writes of each pixel are hidden.
    let stacked = hidden_writes(surface, |s| {
        for fill in [BLACK, WHITE, Rgba(0, 0, 200, 255)] {
            s.push_quad(quad(rect(0.0, 0.0, 10.0, 4.0), fill));
        }
    });
    assert_eq!(stacked, 2 * 40);
    // Quads that do not overlap, and a lone quad, hide nothing.
    let apart = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 4.0, 4.0), WHITE));
        s.push_quad(quad(rect(5.0, 0.0, 4.0, 4.0), WHITE));
    });
    assert_eq!(apart, 0);
}

#[test]
fn a_translucent_or_partial_write_hides_nothing() {
    let surface = Size { w: 10, h: 1 };
    let under = || quad(rect(0.0, 0.0, 8.0, 1.0), WHITE);
    // A translucent quad over an opaque one covers nothing whole.
    let translucent = hidden_writes(surface, |s| {
        s.push_quad(under());
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), Rgba(200, 0, 0, 128)));
    });
    assert_eq!(translucent, 0);
    // An opaque quad with a fractional left edge: its edge pixel has coverage 0.75, so it hides
    // nothing; its three whole pixels hide the three under them.
    let partial = hidden_writes(surface, |s| {
        s.push_quad(under());
        s.push_quad(quad(rect(2.25, 0.0, 4.0, 1.0), Rgba(200, 0, 0, 255)));
    });
    assert_eq!(partial, 3);
    // A translucent write on top of an opaque one is not itself hidden by what is under it, and
    // an opaque write above a translucent one hides it.
    let order = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), Rgba(200, 0, 0, 128)));
        s.push_quad(under());
    });
    assert_eq!(order, 8);
}

/// The pixels of a `w` by `h` surface whose centre lies in the rectangle of a line's quad: its
/// segment `a` to `b`, widened by `reach` on each side and past each end, by the formulas of
/// geometry (not the shader's vertices).
fn centres_in_line_quad(w: u32, h: u32, a: [f64; 2], b: [f64; 2], reach: f64) -> u64 {
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let mut count = 0;
    for y in 0..h {
        for x in 0..w {
            let p = [f64::from(x) + 0.5 - a[0], f64::from(y) + 0.5 - a[1]];
            let along = p[0] * dir[0] + p[1] * dir[1];
            let across = -p[0] * dir[1] + p[1] * dir[0];
            let inside_along = along >= -reach && along <= len + reach;
            count += u64::from(inside_along && across.abs() <= reach);
        }
    }
    count
}

#[test]
fn a_line_hides_only_pixels_inside_its_quad() {
    // A diagonal line, then an opaque quad over the whole surface: the line's writes are
    // hidden, and they are the pixels of its rotated quad, not those of its bounding box.
    let (a, b) = ([4.0, 4.0], [14.0, 10.0]);
    let hidden = hidden_writes(Size { w: 20, h: 16 }, |s| {
        s.push_line(Line {
            from: a,
            to: b,
            width: 1.5,
            color: WHITE,
        });
        s.push_quad(quad(rect(0.0, 0.0, 20.0, 16.0), BLACK));
    });
    // Half the width, 0.75, and the feather pad, 1, reach past the segment.
    let quad_pixels = centres_in_line_quad(20, 16, a.map(f64::from), b.map(f64::from), 1.75);
    assert!(
        quad_pixels > 20,
        "the quad covers some pixels: {quad_pixels}"
    );
    assert_eq!(hidden, quad_pixels);
}

/// A 4 by 4 px surface covered by an opaque quad, then by `over`: the hidden count and pixel
/// (1, 1), which shows that `over` drew opaque pixels (so a count of 0 is not an absent write).
fn over_a_quad(atlases: &ReferenceAtlases, over: impl FnOnce(&mut Scene)) -> (u64, [u8; 4]) {
    let mut s = Scene::default();
    s.push_quad(quad(rect(0.0, 0.0, 4.0, 4.0), Rgba(200, 0, 0, 255)));
    over(&mut s);
    let rendered = render(&s, BLACK, Size { w: 4, h: 4 }, atlases);
    (rendered.hidden_writes, rendered.image.pixel(1, 1))
}

#[test]
fn a_grey_glyph_texel_of_255_hides_nothing() {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(4),
        TextureUpload::region(Atlas::Grey, 0, 0, 4, 4, vec![255; 16]),
    ]);
    let (hidden, pixel) = over_a_quad(&atlases, |s| {
        s.push_glyph(Glyph {
            bounds: rect(0.0, 0.0, 4.0, 4.0),
            uv: rect(0.0, 0.0, 4.0, 4.0),
            color: WHITE,
        });
    });
    assert_eq!(pixel, [255, 255, 255, 255], "the glyph covers the quad");
    assert_eq!(hidden, 0);
}

#[test]
fn a_colour_glyph_texel_hides_nothing() {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::ColorResize(4),
        TextureUpload::region(Atlas::Color, 0, 0, 4, 4, [0, 255, 0, 255].repeat(16)),
    ]);
    let (hidden, pixel) = over_a_quad(&atlases, |s| {
        s.push_color_glyph(ColorGlyph {
            bounds: rect(0.0, 0.0, 4.0, 4.0),
            uv: rect(0.0, 0.0, 4.0, 4.0),
            opacity: 255,
        });
    });
    assert_eq!(pixel, [0, 255, 0, 255], "the glyph covers the quad");
    assert_eq!(hidden, 0);
}

#[test]
fn a_lines_full_coverage_core_hides_nothing() {
    let (hidden, pixel) = over_a_quad(&ReferenceAtlases::new(), |s| {
        s.push_line(Line {
            from: [0.0, 1.5],
            to: [4.0, 1.5],
            width: 3.0,
            color: WHITE,
        });
    });
    assert_eq!(
        pixel,
        [255, 255, 255, 255],
        "the line's core covers the pixel"
    );
    assert_eq!(hidden, 0);
}

#[test]
fn a_shadow_over_a_quad_hides_nothing() {
    // Far from any edge the shader's closed form gives a coverage of 1 (a shadow with no blur
    // here), so a shadow can write alpha 1; it is still not a quad, so nothing under it is hidden
    // (`a_write_that_may_not_hide_hides_nothing` covers the rule for the write itself). The
    // shadow still covers the quad.
    let shadow = || Shadow {
        bounds: rect(0.0, 0.0, 40.0, 40.0),
        radius: 0.0,
        blur: 0.0,
        color: WHITE,
    };
    let mut probe = Scene::default();
    probe.push_shadow(shadow());
    let instance = probe.shadow_instances().next().expect("kept");
    let written = shadow_fs_main(&shadow_flat_outputs(&instance), [20.5, 20.5]);
    let alpha = written.expect("inside the clip")[3];
    assert!((0.99..=1.0).contains(&alpha), "{alpha}");
    let mut s = Scene::default();
    s.push_quad(quad(rect(0.0, 0.0, 40.0, 40.0), Rgba(200, 0, 0, 255)));
    s.push_shadow(shadow());
    let rendered = render(&s, BLACK, Size { w: 40, h: 40 }, &ReferenceAtlases::new());
    assert_eq!(rendered.image.pixel(20, 20), [255, 255, 255, 255]);
    assert_eq!(rendered.hidden_writes, 0);
}

#[test]
fn a_write_that_may_not_hide_hides_nothing() {
    let mut target = Target::new(Image::filled(Size { w: 1, h: 1 }, [0, 0, 0, 255]));
    let opaque = [1.0, 1.0, 1.0, 1.0];
    target.write(0, 0, [0.5, 0.5, 0.5, 0.5], false);
    // Alpha 1, but not a quad: nothing under it is hidden.
    target.write(0, 0, opaque, false);
    assert_eq!(target.finish().hidden_writes, 0);
    let mut target = Target::new(Image::filled(Size { w: 1, h: 1 }, [0, 0, 0, 255]));
    target.write(0, 0, [0.5, 0.5, 0.5, 0.5], false);
    target.write(0, 0, opaque, false);
    // A quad of alpha 1 hides both writes under it.
    target.write(0, 0, opaque, true);
    assert_eq!(target.finish().hidden_writes, 2);
}

#[test]
fn a_quad_hides_what_every_kind_wrote_under_it() {
    // The other way round: a glyph, a line and a shadow under an opaque quad are all hidden.
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(1),
        TextureUpload::region(Atlas::Grey, 0, 0, 1, 1, vec![255]),
    ]);
    let hidden = hidden_writes_with(Size { w: 1, h: 1 }, &atlases, |s| {
        s.push_shadow(Shadow {
            bounds: rect(0.0, 0.0, 1.0, 1.0),
            radius: 0.0,
            blur: 0.0,
            color: WHITE,
        });
        s.push_glyph(Glyph {
            bounds: rect(0.0, 0.0, 1.0, 1.0),
            uv: rect(0.0, 0.0, 1.0, 1.0),
            color: WHITE,
        });
        s.push_line(Line {
            from: [0.0, 0.5],
            to: [1.0, 0.5],
            width: 3.0,
            color: WHITE,
        });
        s.push_quad(quad(rect(0.0, 0.0, 1.0, 1.0), Rgba(200, 0, 0, 255)));
    });
    assert_eq!(hidden, 3);
}

#[test]
fn a_nearly_opaque_quad_hides_nothing() {
    let surface = Size { w: 8, h: 1 };
    // Alpha 254 of 255 is 0.996: not opaque.
    let alpha_254 = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), WHITE));
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), Rgba(200, 0, 0, 254)));
    });
    assert_eq!(alpha_254, 0);
    // A left edge at 2.01: pixel 2 is covered 0.99, not 1.
    let edge = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), WHITE));
        s.push_quad(quad(rect(2.01, 0.0, 4.0, 1.0), Rgba(200, 0, 0, 255)));
    });
    // Pixels 3 to 5 are whole (centres 3.5 to 5.5 against the right edge 6.01); pixel 6's
    // centre 6.5 is past it.
    assert_eq!(edge, 3);
}
