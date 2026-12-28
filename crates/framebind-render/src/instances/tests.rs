use super::*;
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::scene::{ColorGlyph, Glyph, Kind, LINE_FEATHER_PAD, Line, Quad, Scene, Shadow};
use crate::test_support::{COMMON_WGSL, LINE_CLAMPED_WGSL, LINE_WGSL};
use crate::testing;
use std::mem::{offset_of, size_of};

#[test]
fn instance_sizes_match_shader_layout() {
    assert_eq!(size_of::<QuadInstance>(), 96);
    assert_eq!(size_of::<LineInstance>(), 64);
    assert_eq!(std::mem::align_of::<LineInstance>() % 4, 0);
    assert_eq!(size_of::<ShadowInstance>(), 64);
    assert_eq!(size_of::<GlyphInstance>(), 64);
    assert_eq!(size_of::<ColorGlyphInstance>(), 64);
}

#[test]
fn glyph_debug_hides_place_and_size() {
    let mut scene = Scene::default();
    // Numbers that appear nowhere else in the output.
    let bounds = Rect {
        x: 101.0,
        y: 102.0,
        w: 103.0,
        h: 104.0,
    };
    let uv = Rect {
        x: 105.0,
        y: 106.0,
        w: 107.0,
        h: 108.0,
    };
    scene.push_glyph(Glyph {
        bounds,
        uv,
        color: Rgba(255, 0, 0, 255),
    });
    scene.push_color_glyph(ColorGlyph {
        bounds,
        uv,
        opacity: 128,
    });
    let drawn = testing::instances(&scene);
    assert_eq!(drawn.glyphs[0].uv, [105.0, 106.0, 107.0, 108.0]);
    let shown = [
        format!("{:?} {:#?}", drawn.glyphs, drawn.glyphs),
        format!("{:?} {:#?}", drawn.color_glyphs, drawn.color_glyphs),
    ];
    for shown in &shown {
        for hidden in 101..=108 {
            assert!(!shown.contains(&hidden.to_string()), "{hidden}: {shown}");
        }
        assert!(
            !shown.contains("uv") && !shown.contains("bounds"),
            "{shown}"
        );
        assert!(shown.contains("clip"), "{shown}");
    }
    assert!(shown[0].contains("color: [1.0, 0.0, 0.0, 1.0]"));
    assert!(shown[1].contains("opacity: 0.5"));
}

#[test]
fn the_picture_instance_is_80_bytes() {
    use crate::pipelines::{F1, F4, PICTURE_LAYOUT};
    assert_eq!(size_of::<PictureInstance>(), 80);
    assert_eq!(std::mem::align_of::<PictureInstance>(), 4);
    assert_eq!(offset_of!(PictureInstance, opacity), 64);
    assert_eq!(offset_of!(PictureInstance, sequence), 68);
    assert_eq!(offset_of!(PictureInstance, color_factor), 72);
    assert_eq!(offset_of!(PictureInstance, generation), 76);
    assert_eq!(sequence_offset(Kind::Picture), Some(68));
    assert_eq!(PICTURE_LAYOUT.stride, 80);
    assert_eq!(
        PICTURE_LAYOUT.attrs,
        [(F4, 0), (F4, 16), (F4, 32), (F4, 48), (F1, 64), (F1, 72)],
        "no attribute reads the number or the generation"
    );
}

#[test]
fn glass_instance_layout_matches_table() {
    use crate::pipelines::{F1, F4, GLASS_LAYOUT, U1};
    assert_eq!(size_of::<GlassInstance>(), 208);
    assert_eq!(size_of::<GlassInstance>() % 16, 0);
    assert_eq!(std::mem::align_of::<GlassInstance>(), 4);
    let table = [
        (offset_of!(GlassInstance, bounds), 0),
        (offset_of!(GlassInstance, radii), 16),
        (offset_of!(GlassInstance, border), 32),
        (offset_of!(GlassInstance, clip), 48),
        (offset_of!(GlassInstance, tone), 64),
        (offset_of!(GlassInstance, lens_rim), 80),
        (offset_of!(GlassInstance, rim_c), 96),
        (offset_of!(GlassInstance, rim_mix), 112),
        (offset_of!(GlassInstance, backdrop), 128),
        (offset_of!(GlassInstance, border_width), 144),
        (offset_of!(GlassInstance, color_factor), 148),
        (offset_of!(GlassInstance, backdrop_origin), 152),
        (offset_of!(GlassInstance, opacity), 156),
        (offset_of!(GlassInstance, sharp_read), 160),
        (offset_of!(GlassInstance, blurred_read), 164),
        (offset_of!(GlassInstance, blurred_bend), 168),
        (offset_of!(GlassInstance, fallback), 172),
        (offset_of!(GlassInstance, sequence), 188),
        (offset_of!(GlassInstance, flags), 192),
    ];
    for (i, (got, want)) in table.into_iter().enumerate() {
        assert_eq!(got, want, "field {i} of the table");
    }
    assert_eq!(PLACED_GLASS_SEQUENCE, 188);
    assert_eq!(sequence_offset(Kind::Glass), sequence_offset(Kind::Quad));
    assert_eq!(GLASS_LAYOUT.stride, 208);
    // Every Vulkan device supports 16 attributes.
    let vectors: Vec<(crate::vertex_format::VertexFormat, usize)> =
        (0..9).map(|i| (F4, 16 * i)).collect();
    assert_eq!(GLASS_LAYOUT.attrs[..9], vectors[..]);
    assert_eq!(
        GLASS_LAYOUT.attrs[9..],
        [
            (F1, 144),
            (F1, 148),
            (U1, 152),
            (F1, 156),
            (F1, 160),
            (F1, 164),
            (F1, 168)
        ],
        "no attribute reads the fallback, the number or the flags"
    );
    assert!(GLASS_LAYOUT.attrs.len() <= 16);
}

#[test]
fn the_opaque_instance_is_32_bytes() {
    assert_eq!(size_of::<OpaqueInstance>(), 32);
    assert_eq!(std::mem::align_of::<OpaqueInstance>() % 4, 0);
    assert_eq!(offset_of!(OpaqueInstance, rect), 0);
    assert_eq!(offset_of!(OpaqueInstance, fill), 8);
    assert_eq!(offset_of!(OpaqueInstance, sequence), 24);
    let instance = OpaqueInstance::new([1, 2, 3, 4], [0.25; 4], 7);
    assert_eq!(
        (instance.rect, instance.fill, instance.sequence),
        ([1, 2, 3, 4], [0.25; 4], 7)
    );
}

#[test]
fn sequence_numbers_fit_the_existing_padding() {
    // The number starts where the vertex shader's inputs end.
    for (kind, size, shader_end, at) in [
        (Kind::Quad, 96, 84, offset_of!(QuadInstance, sequence)),
        (Kind::Shadow, 64, 56, offset_of!(ShadowInstance, sequence)),
        (Kind::Line, 64, 52, offset_of!(LineInstance, sequence)),
    ] {
        assert_eq!(at, shader_end, "{kind:?}: the number's offset");
        assert_eq!(sequence_offset(kind), Some(at), "{kind:?}: its lookup");
        assert!(at + size_of::<u32>() <= size, "{kind:?}: inside the stride");
    }
    assert_eq!(size_of::<QuadInstance>(), 96);
    assert_eq!(size_of::<ShadowInstance>(), 64);
    assert_eq!(size_of::<LineInstance>(), 64);
    assert_eq!(size_of::<ColorGlyphInstance>(), 64);
    // The colour glyph's number sits in the gap before its darken factor.
    assert_eq!(offset_of!(ColorGlyphInstance, sequence), 52);
    assert_eq!(offset_of!(ColorGlyphInstance, color_factor), 56);
    assert_eq!(
        sequence_offset(Kind::ColorGlyph),
        Some(offset_of!(ColorGlyphInstance, sequence))
    );
    assert_eq!(sequence_offset(Kind::Glyph), None);
}

#[test]
fn instances_carry_no_number_by_default() {
    let r = Rect {
        x: 1.0,
        y: 2.0,
        w: 3.0,
        h: 4.0,
    };
    let s = one_of_each(r, Rgba(255, 255, 255, 255), r);
    let d = testing::instances(&s);
    assert_eq!(d.quads[0].sequence, 0);
    assert_eq!(d.shadows[0].sequence, 0);
    assert_eq!(d.lines[0].sequence, 0);
    assert_eq!(d.color_glyphs[0].sequence, 0);
    let pad_is_zero = |bytes: &[u8], from: usize| bytes[from..].iter().all(|&b| b == 0);
    assert!(pad_is_zero(bytemuck::bytes_of(&d.quads[0]), 84));
    assert!(pad_is_zero(bytemuck::bytes_of(&d.shadows[0]), 56));
    assert!(pad_is_zero(bytemuck::bytes_of(&d.lines[0]), 52));
    let colour = bytemuck::bytes_of(&d.color_glyphs[0]);
    assert!(colour[52..56].iter().all(|&b| b == 0), "the number's bytes");
    assert_eq!(colour[56..60], 1.0_f32.to_le_bytes());
    assert!(
        pad_is_zero(&colour[60..], 0),
        "the padding after the factor"
    );
}

fn one_of_each(r: Rect, white: Rgba, clip: Rect) -> Scene {
    let mut s = Scene::default();
    s.push_clip(clip);
    s.push_quad(Quad {
        bounds: r,
        radii: [1.0, 2.0, 3.0, 4.0],
        fill: white,
        border_width: 2.0,
        border: Rgba(255, 0, 0, 0),
    });
    s.push_shadow(Shadow {
        bounds: r,
        radius: 5.0,
        blur: 6.0,
        color: white,
    });
    s.push_glyph(Glyph {
        bounds: r,
        uv: r,
        color: white,
    });
    s.push_color_glyph(ColorGlyph {
        bounds: r,
        uv: Rect { x: 5.0, ..r },
        opacity: 51,
    });
    s.push_line(Line {
        from: [1.0, 2.0],
        to: [7.0, 9.0],
        width: 3.0,
        color: white,
    });
    s
}

#[test]
fn instances_convert_colors_and_fields() {
    let r = Rect {
        x: 1.0,
        y: 2.0,
        w: 3.0,
        h: 4.0,
    };
    let white = Rgba(255, 255, 255, 255);
    let clip = Rect {
        x: 0.0,
        y: 1.0,
        w: 50.0,
        h: 60.0,
    };
    let s = one_of_each(r, white, clip);
    let d = testing::instances(&s);
    assert_eq!(d.lines[0].points, [1.0, 2.0, 7.0, 9.0]);
    assert_eq!(d.lines[0].half_width, 1.5);
    assert_eq!(d.lines[0].color, [1.0; 4]);
    assert_eq!(d.quads[0].bounds, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(d.quads[0].radii, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(d.quads[0].fill, [1.0; 4]);
    assert_eq!(d.quads[0].border, [0.0; 4]);
    assert_eq!(d.quads[0].border_width, 2.0);
    assert_eq!((d.shadows[0].radius, d.shadows[0].blur), (5.0, 6.0));
    assert_eq!(d.shadows[0].color, [1.0; 4]);
    assert_eq!(d.glyphs[0].uv, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(d.glyphs[0].color, [1.0; 4]);
    assert_eq!(d.color_glyphs[0].bounds, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(d.color_glyphs[0].uv, [5.0, 2.0, 3.0, 4.0]);
    assert_eq!(d.color_glyphs[0].opacity, 0.2);
    for c in [
        d.quads[0].clip,
        d.shadows[0].clip,
        d.glyphs[0].clip,
        d.color_glyphs[0].clip,
        d.lines[0].clip,
    ] {
        assert_eq!(c, [0.0, 1.0, 50.0, 60.0]);
    }
}

#[test]
fn the_shader_feather_pad_matches_the_scene() {
    for (file, body) in [
        ("line.wgsl", LINE_WGSL),
        ("line_clamped.wgsl", LINE_CLAMPED_WGSL),
    ] {
        let source = format!("{COMMON_WGSL}\n{body}");
        let module = naga::front::wgsl::parse_str(&source).expect("the shader parses");
        let (_, pad) = module
            .constants
            .iter()
            .find(|(_, c)| c.name.as_deref() == Some("FEATHER_PAD"))
            .unwrap_or_else(|| panic!("{file} declares const FEATHER_PAD"));
        let value = match module.global_expressions[pad.init] {
            naga::Expression::Literal(naga::Literal::F32(v)) => v,
            ref other => panic!("FEATHER_PAD is not an f32 literal: {other:?}"),
        };
        assert_eq!(
            value, LINE_FEATHER_PAD,
            "FEATHER_PAD in {file} and LINE_FEATHER_PAD in scene/mod.rs differ"
        );
    }
}
