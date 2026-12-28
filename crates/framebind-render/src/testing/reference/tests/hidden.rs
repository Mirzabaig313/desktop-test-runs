//! The count of hidden writes. Every kind of write can be hidden, but only a quad hides.

use super::*;
use crate::testing::reference::shaders::{shadow_flat_outputs, shadow_fs_main};
use crate::testing::reference::target::Target;

fn hidden_writes(surface: Size, push: impl FnOnce(&mut Scene)) -> u64 {
    hidden_writes_with(surface, &ReferenceAtlases::new(), push)
}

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
    // The second quad covers half of the first.
    let half = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 4.0), WHITE));
        s.push_quad(quad(rect(4.0, 0.0, 4.0, 4.0), Rgba(200, 0, 0, 255)));
    });
    assert_eq!(half, 16);
    // The other way round, the whole small quad is hidden.
    let small_first = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(4.0, 0.0, 4.0, 4.0), Rgba(200, 0, 0, 255)));
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 4.0), WHITE));
    });
    assert_eq!(small_first, 16);
    // The bottom two writes of each pixel are hidden.
    let stacked = hidden_writes(surface, |s| {
        for fill in [BLACK, WHITE, Rgba(0, 0, 200, 255)] {
            s.push_quad(quad(rect(0.0, 0.0, 10.0, 4.0), fill));
        }
    });
    assert_eq!(stacked, 2 * 40);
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
    let translucent = hidden_writes(surface, |s| {
        s.push_quad(under());
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), Rgba(200, 0, 0, 128)));
    });
    assert_eq!(translucent, 0);
    // The edge pixel has a coverage of 0.75, so it hides nothing.
    let partial = hidden_writes(surface, |s| {
        s.push_quad(under());
        s.push_quad(quad(rect(2.25, 0.0, 4.0, 1.0), Rgba(200, 0, 0, 255)));
    });
    assert_eq!(partial, 3);
    // An opaque write hides a translucent one under it, not the other way round.
    let order = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), Rgba(200, 0, 0, 128)));
        s.push_quad(under());
    });
    assert_eq!(order, 8);
}

/// By geometry, not from the shader's vertices: the segment widened by `reach` on each side and
/// past each end.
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
    // The hidden writes are the pixels of the line's rotated quad, not of its bounding box.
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
    // Half the width, 0.75, and the feather pad, 1.
    let quad_pixels = centres_in_line_quad(20, 16, a.map(f64::from), b.map(f64::from), 1.75);
    assert!(
        quad_pixels > 20,
        "the quad covers some pixels: {quad_pixels}"
    );
    assert_eq!(hidden, quad_pixels);
}

/// The hidden count and pixel (1, 1), which shows that `over` drew.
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
    // A shadow with no blur has a coverage of 1 far from its edges.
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
    // Alpha 1, but not a quad.
    target.write(0, 0, opaque, false);
    assert_eq!(target.finish().hidden_writes, 0);
    let mut target = Target::new(Image::filled(Size { w: 1, h: 1 }, [0, 0, 0, 255]));
    target.write(0, 0, [0.5, 0.5, 0.5, 0.5], false);
    target.write(0, 0, opaque, false);
    target.write(0, 0, opaque, true);
    assert_eq!(target.finish().hidden_writes, 2);
}

#[test]
fn a_quad_hides_what_every_kind_wrote_under_it() {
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
    // Alpha 254 of 255 is not opaque.
    let alpha_254 = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), WHITE));
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), Rgba(200, 0, 0, 254)));
    });
    assert_eq!(alpha_254, 0);
    // Pixel 2 is covered 0.99.
    let edge = hidden_writes(surface, |s| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 1.0), WHITE));
        s.push_quad(quad(rect(2.01, 0.0, 4.0, 1.0), Rgba(200, 0, 0, 255)));
    });
    // The centre 6.5 is past the right edge, 6.01.
    assert_eq!(edge, 3);
}
