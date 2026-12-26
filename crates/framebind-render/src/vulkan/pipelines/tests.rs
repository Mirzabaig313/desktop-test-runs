use std::mem::{offset_of, size_of};

use naga::{Binding, ShaderStage, TypeInner};

use super::*;
use crate::instances::{
    ColorGlyphInstance, GlyphInstance, LineInstance, QuadInstance, ShadowInstance,
};
use crate::pipelines::{F1, F4, U1, U16X4};
use crate::vertex_format::VertexFormat;

const COMMON: &str = include_str!("../../../shaders/common.wgsl");
const ROUNDED_RECT: &str = include_str!("../../../shaders/rounded_rect.wgsl");

/// `(location, byte size)` of each `@location` input of a shader's `vs_main`, sorted. The quads
/// include `rounded_rect.wgsl`; to the others it is two functions they do not call.
fn wgsl_attributes(body: &str) -> Vec<(u32, u32)> {
    let source = format!("{COMMON}\n{ROUNDED_RECT}\n{body}");
    let module = naga::front::wgsl::parse_str(&source).expect("shader parses");
    let entry = module
        .entry_points
        .iter()
        .find(|e| e.name == "vs_main" && e.stage == ShaderStage::Vertex)
        .expect("vs_main");
    let ctx = module.to_ctx();
    let mut out = Vec::new();
    for arg in &entry.function.arguments {
        if let TypeInner::Struct { members, .. } = &module.types[arg.ty].inner {
            for m in members {
                if let Some(Binding::Location { location, .. }) = m.binding {
                    out.push((location, module.types[m.ty].inner.size(ctx)));
                }
            }
        }
    }
    out.sort_unstable();
    out
}

#[test]
fn push_constants_are_48_bytes_on_both_sides() {
    // The block `common.wgsl` gives every shader, as naga sizes it.
    let source = format!(
        "{COMMON}\n{ROUNDED_RECT}\n{}",
        include_str!("../../../shaders/quad.wgsl")
    );
    let module = naga::front::wgsl::parse_str(&source).expect("shader parses");
    let ctx = module.to_ctx();
    let blocks: Vec<_> = module
        .global_variables
        .iter()
        .filter(|(_, g)| g.space == naga::AddressSpace::Immediate)
        .map(|(_, g)| &module.types[g.ty])
        .collect();
    assert_eq!(blocks.len(), 1, "one push constant block");
    let block_bytes = blocks[0].inner.size(ctx);
    assert_eq!(block_bytes, 48, "the WGSL block");
    let TypeInner::Struct { members, .. } = &blocks[0].inner else {
        panic!("the push constant block is not a struct");
    };
    // The batch's sequence base: a `u32` right after the viewport and the atlas size.
    let base = members
        .iter()
        .find(|m| m.name.as_deref() == Some("sequence_base"))
        .expect("a sequence_base member");
    assert_eq!(base.offset, 16);
    assert_eq!(
        module.types[base.ty].inner,
        TypeInner::Scalar(naga::Scalar::U32)
    );

    // The Rust side: the constant and the range the pipeline layouts declare.
    assert_eq!(PUSH_CONSTANT_BYTES, block_bytes);
    let range = push_constant_range();
    assert_eq!(range.size, block_bytes);
    assert_eq!(range.offset, 0);
    assert_eq!(range.stage_flags, vk::ShaderStageFlags::VERTEX);
}

fn format_bytes(format: VertexFormat) -> u32 {
    match format {
        F4 => 16,
        F1 => 4,
        other => panic!("unexpected attribute format {other:?}"),
    }
}

#[test]
fn instance_strides_match_the_wgsl_structs() {
    let pipelines = [
        (
            "shadow",
            include_str!("../../../shaders/shadow.wgsl"),
            &SHADOW_LAYOUT,
            size_of::<ShadowInstance>(),
            offset_of!(ShadowInstance, clip),
        ),
        (
            "quad",
            include_str!("../../../shaders/quad.wgsl"),
            &QUAD_LAYOUT,
            size_of::<QuadInstance>(),
            offset_of!(QuadInstance, clip),
        ),
        (
            "line",
            include_str!("../../../shaders/line.wgsl"),
            &LINE_LAYOUT,
            size_of::<LineInstance>(),
            offset_of!(LineInstance, clip),
        ),
        (
            "glyph",
            include_str!("../../../shaders/glyph.wgsl"),
            &GLYPH_LAYOUT,
            size_of::<GlyphInstance>(),
            offset_of!(GlyphInstance, clip),
        ),
        (
            "color_glyph",
            include_str!("../../../shaders/color_glyph.wgsl"),
            &COLOR_GLYPH_LAYOUT,
            size_of::<ColorGlyphInstance>(),
            offset_of!(ColorGlyphInstance, clip),
        ),
    ];
    for (name, body, layout, size, clip) in pipelines {
        assert_eq!(layout.stride, size, "{name}: stride");
        let declared: Vec<(u32, u32)> = (0u32..)
            .zip(layout.attrs)
            .map(|(location, &(format, _))| (location, format_bytes(format)))
            .collect();
        assert_eq!(declared, wgsl_attributes(body), "{name}: attributes");
        let mut end = 0;
        for &(format, offset) in layout.attrs {
            assert!(offset >= end, "{name}: attribute at {offset} overlaps");
            end = offset + format_bytes(format) as usize;
        }
        assert!(end <= layout.stride, "{name}: attributes past the stride");
        assert!(
            layout.attrs.contains(&(F4, clip)),
            "{name}: clip is not an attribute"
        );
    }
}

#[test]
fn every_pipeline_blends_premultiplied_over_in_colour_and_alpha() {
    // The reference renderer models this blend: `src + dst * (1 - src.a)` on every channel.
    let [b] = premultiplied_over();
    assert_eq!(b.blend_enable, vk::TRUE);
    assert_eq!(
        (
            b.src_color_blend_factor,
            b.dst_color_blend_factor,
            b.color_blend_op
        ),
        (
            vk::BlendFactor::ONE,
            vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            vk::BlendOp::ADD
        )
    );
    assert_eq!(
        (
            b.src_alpha_blend_factor,
            b.dst_alpha_blend_factor,
            b.alpha_blend_op
        ),
        (
            vk::BlendFactor::ONE,
            vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            vk::BlendOp::ADD
        )
    );
    assert_eq!(b.color_write_mask, vk::ColorComponentFlags::RGBA);
}

#[test]
fn the_atlases_are_sampled_at_the_nearest_texel_clamped_to_the_edge() {
    // The reference renderer's glyph replica reads texel `floor(uv * side)`, clamped.
    let s = atlas_sampler_info();
    assert_eq!(
        (s.mag_filter, s.min_filter),
        (vk::Filter::NEAREST, vk::Filter::NEAREST)
    );
    assert_eq!(s.mipmap_mode, vk::SamplerMipmapMode::NEAREST);
    let clamp = vk::SamplerAddressMode::CLAMP_TO_EDGE;
    assert_eq!(
        (s.address_mode_u, s.address_mode_v, s.address_mode_w),
        (clamp, clamp, clamp)
    );
    assert_eq!((s.min_lod, s.max_lod), (0.0, 0.0));
    assert_eq!(s.unnormalized_coordinates, vk::FALSE);
}

#[test]
fn scaled_glyphs_use_a_linear_clamped_sampler() {
    // The second sampler, binding 2 of the atlas set, reads the flagged (scaled) glyphs; the
    // first stays the nearest-texel one of the test above.
    let s = linear_atlas_sampler_info();
    assert_eq!(
        (s.mag_filter, s.min_filter),
        (vk::Filter::LINEAR, vk::Filter::LINEAR)
    );
    assert_eq!(s.mipmap_mode, vk::SamplerMipmapMode::NEAREST);
    let clamp = vk::SamplerAddressMode::CLAMP_TO_EDGE;
    assert_eq!(
        (s.address_mode_u, s.address_mode_v, s.address_mode_w),
        (clamp, clamp, clamp)
    );
    assert_eq!((s.min_lod, s.max_lod), (0.0, 0.0));
    assert_eq!(s.unnormalized_coordinates, vk::FALSE);
    assert_eq!(s.anisotropy_enable, vk::FALSE);
}

#[test]
fn the_atlas_set_has_an_image_and_two_samplers() {
    // The glyph shaders declare these numbers (`tests/shader_layout.rs`).
    let bindings = atlas_set_bindings();
    let got: Vec<(u32, vk::DescriptorType, u32, vk::ShaderStageFlags)> = bindings
        .iter()
        .map(|b| {
            (
                b.binding,
                b.descriptor_type,
                b.descriptor_count,
                b.stage_flags,
            )
        })
        .collect();
    let fragment = vk::ShaderStageFlags::FRAGMENT;
    assert_eq!(
        got,
        [
            (0, vk::DescriptorType::SAMPLED_IMAGE, 1, fragment),
            (1, vk::DescriptorType::SAMPLER, 1, fragment),
            (2, vk::DescriptorType::SAMPLER, 1, fragment),
        ]
    );
}

#[test]
fn the_pool_holds_every_binding_of_every_set() {
    let counts = |sets| -> Vec<(vk::DescriptorType, u32)> {
        atlas_pool_sizes(sets)
            .iter()
            .map(|s| (s.ty, s.descriptor_count))
            .collect()
    };
    // One image and two samplers per set.
    assert_eq!(
        counts(ATLAS_SETS),
        [
            (vk::DescriptorType::SAMPLED_IMAGE, ATLAS_SETS),
            (vk::DescriptorType::SAMPLER, 2 * ATLAS_SETS),
        ]
    );
    assert_eq!(ATLAS_SETS, 2, "the grey atlas and the colour atlas");
    assert_eq!(
        counts(3),
        [
            (vk::DescriptorType::SAMPLED_IMAGE, 3),
            (vk::DescriptorType::SAMPLER, 6)
        ]
    );
}

#[test]
fn the_variant_set_covers_four_kinds_only() {
    let kinds: Vec<Kind> = POSITION_VARIANTS.iter().map(|v| v.kind).collect();
    assert_eq!(
        kinds,
        [Kind::Shadow, Kind::Quad, Kind::Glyph, Kind::ColorGlyph],
        "line.wgsl already computes from the position and has no variant"
    );
    for v in &POSITION_VARIANTS {
        let (base_layout, base_words, atlas) = match v.kind {
            Kind::Shadow => (&SHADOW_LAYOUT, SHADOW, false),
            Kind::Quad => (&QUAD_LAYOUT, QUAD, false),
            Kind::Glyph => (&GLYPH_LAYOUT, GLYPH, true),
            Kind::ColorGlyph => (&COLOR_GLYPH_LAYOUT, COLOR_GLYPH, true),
            Kind::Picture | Kind::Glass | Kind::Line => {
                unreachable!("no picture, glass or line variant")
            }
        };
        // The variant reads the same instance struct through the same layout, and a glyph
        // variant samples an atlas through the shared glyph pipeline layout.
        // Compared by value: Rust promises no single address for a `const` item.
        assert_eq!(v.layout, base_layout, "{:?}: layout", v.kind);
        assert_eq!(v.samples_atlas, atlas, "{:?}: atlas", v.kind);
        assert_ne!(v.words.fragment, base_words.fragment, "{:?}", v.kind);
    }
}

#[test]
fn the_chosen_set_picks_each_kinds_pipeline() {
    use ash::vk::Handle;
    let handle = |n: u64| vk::Pipeline::from_raw(n);
    let mut p = Pipelines::null();
    (p.shadow, p.quad, p.line, p.glyph, p.color_glyph) =
        (handle(1), handle(2), handle(3), handle(4), handle(5));
    let bases = [
        (Kind::Shadow, 1),
        (Kind::Quad, 2),
        (Kind::Line, 3),
        (Kind::Glyph, 4),
        (Kind::ColorGlyph, 5),
    ];
    for (kind, base) in bases {
        assert_eq!(p.pipeline(PipelineSet::Interpolated, kind), handle(base));
    }
    // Before the position set exists its kinds read as null (which is why `VulkanBackend`
    // chooses it only after `create_position_set` succeeded); the line has no variant.
    for (kind, base) in bases {
        let want = if kind == Kind::Line {
            handle(base)
        } else {
            vk::Pipeline::null()
        };
        assert_eq!(p.pipeline(PipelineSet::Position, kind), want, "{kind:?}");
    }
    for (i, slot) in p.position.iter_mut().enumerate() {
        *slot = handle(10 + i as u64);
    }
    for (i, variant) in POSITION_VARIANTS.iter().enumerate() {
        assert_eq!(
            p.pipeline(PipelineSet::Position, variant.kind),
            handle(10 + i as u64),
            "{:?}",
            variant.kind
        );
    }
    assert_eq!(p.pipeline(PipelineSet::Position, Kind::Line), handle(3));
    // The interpolated set is untouched by the variants.
    assert_eq!(p.pipeline(PipelineSet::Interpolated, Kind::Quad), handle(2));
}

#[test]
fn the_clamped_set_picks_its_own_pipelines() {
    use ash::vk::Handle;
    let handle = |n: u64| vk::Pipeline::from_raw(n);
    let mut p = Pipelines::null();
    (p.shadow, p.quad, p.line, p.glyph, p.color_glyph) =
        (handle(1), handle(2), handle(3), handle(4), handle(5));
    for (i, slot) in p.position.iter_mut().enumerate() {
        *slot = handle(10 + i as u64);
    }
    // Before the set is made its five kinds read as null, as the position set's four do. The
    // line's clip test pipeline is today's in every set.
    for variant in &CLAMPED_VARIANTS {
        assert_eq!(
            p.pipeline(PipelineSet::Clamped, variant.kind),
            vk::Pipeline::null(),
            "{:?}",
            variant.kind
        );
    }
    assert_eq!(
        p.line_pipeline(LineRoute::WithClipTest, RenderPassUse::ColourOnly),
        handle(3)
    );
    assert_eq!(
        p.line_pipeline(LineRoute::WithoutClipTest, RenderPassUse::ColourOnly),
        vk::Pipeline::null()
    );
    assert!(!p.has_clamped_set());
    // One pipeline is not the set: the lab's check needs all five.
    p.clamped[0] = handle(20);
    assert!(!p.has_clamped_set());
    // The line is part of it: four of five are not the set.
    for (i, slot) in p.clamped.iter_mut().enumerate().take(4) {
        *slot = handle(20 + i as u64);
    }
    assert!(!p.has_clamped_set());
    for (i, slot) in p.clamped.iter_mut().enumerate() {
        *slot = handle(20 + i as u64);
    }
    // The picture's is part of it too.
    assert!(!p.has_clamped_set());
    p.pictures.put(PictureVariant::Clamped, handle(29));
    assert!(p.has_clamped_set());
    assert_eq!(p.pipeline(PipelineSet::Clamped, Kind::Picture), handle(29));
    for (i, variant) in CLAMPED_VARIANTS.iter().enumerate() {
        assert_eq!(
            p.pipeline(PipelineSet::Clamped, variant.kind),
            handle(20 + i as u64),
            "{:?}",
            variant.kind
        );
    }
    // A line with no clip test is the set's own pipeline, and one with the test is today's.
    assert_eq!(
        p.line_pipeline(LineRoute::WithoutClipTest, RenderPassUse::ColourOnly),
        p.pipeline(PipelineSet::Clamped, Kind::Line)
    );
    assert_eq!(
        p.line_pipeline(LineRoute::WithoutClipTest, RenderPassUse::ColourOnly),
        handle(24)
    );
    assert_eq!(
        p.line_pipeline(LineRoute::WithClipTest, RenderPassUse::ColourOnly),
        handle(3)
    );
    // The other sets are untouched.
    assert_eq!(p.pipeline(PipelineSet::Position, Kind::Quad), handle(11));
    assert_eq!(p.pipeline(PipelineSet::Position, Kind::Line), handle(3));
    assert_eq!(p.pipeline(PipelineSet::Interpolated, Kind::Quad), handle(2));
}

#[test]
fn each_set_and_pass_b_has_its_picture_pipeline() {
    use ash::vk::Handle;
    let handle = |n: u64| vk::Pipeline::from_raw(n);
    let mut p = Pipelines::null();
    // None before its set is made.
    for set in [
        PipelineSet::Interpolated,
        PipelineSet::Position,
        PipelineSet::Clamped,
    ] {
        assert_eq!(
            p.pipeline(set, Kind::Picture),
            vk::Pipeline::null(),
            "{set:?}"
        );
    }
    for (n, variant) in [
        PictureVariant::Interpolated,
        PictureVariant::Position,
        PictureVariant::Clamped,
        PictureVariant::Depth,
    ]
    .into_iter()
    .enumerate()
    {
        p.pictures.put(variant, handle(40 + n as u64));
    }
    assert_eq!(
        p.pipeline(PipelineSet::Interpolated, Kind::Picture),
        handle(40)
    );
    assert_eq!(p.pipeline(PipelineSet::Position, Kind::Picture), handle(41));
    assert_eq!(p.pipeline(PipelineSet::Clamped, Kind::Picture), handle(42));
    let set = PipelineSet::Clamped;
    assert_eq!(
        p.pipeline_for(PipelineRef::Kind(set, Kind::Picture)),
        handle(42)
    );
    assert_eq!(
        p.pipeline_for(PipelineRef::PassB(Kind::Picture)),
        handle(43)
    );
}

#[test]
fn a_pipeline_ref_resolves_to_its_own_slot() {
    use ash::vk::Handle;
    let handle = |n: u64| vk::Pipeline::from_raw(n);
    let mut p = Pipelines::null();
    (p.shadow, p.quad, p.line, p.glyph, p.color_glyph) =
        (handle(1), handle(2), handle(3), handle(4), handle(5));
    p.opaque_runs = handle(6);
    p.opaque_depth = handle(7);
    for (i, slot) in p.pass_b.iter_mut().enumerate() {
        *slot = handle(10 + i as u64);
    }
    let pass = RenderPassUse::ColourDepth;
    let resolved = |pipeline| p.pipeline_for(pipeline);
    // Pass A's flat pipeline writes depth, the runs' does not: each pass has its own.
    assert_eq!(resolved(PipelineRef::Opaque(pass)), handle(7));
    assert_eq!(
        resolved(PipelineRef::Opaque(RenderPassUse::ColourOnly)),
        handle(6)
    );
    // Pass B's kinds are the slots of `PASS_B_VARIANTS`; its two lines are the last two.
    for (kind, slot) in [
        (Kind::Shadow, 10),
        (Kind::Quad, 11),
        (Kind::Glyph, 12),
        (Kind::ColorGlyph, 13),
    ] {
        assert_eq!(resolved(PipelineRef::PassB(kind)), handle(slot), "{kind:?}");
    }
    assert_eq!(
        resolved(PipelineRef::Line(LineRoute::WithoutClipTest, pass)),
        handle(14)
    );
    assert_eq!(
        resolved(PipelineRef::Line(LineRoute::WithClipTest, pass)),
        handle(15)
    );
    // The colour-only pass reads today's pipelines.
    assert_eq!(
        resolved(PipelineRef::Kind(PipelineSet::Interpolated, Kind::Quad)),
        handle(2)
    );
    assert_eq!(
        resolved(PipelineRef::Line(
            LineRoute::WithClipTest,
            RenderPassUse::ColourOnly
        )),
        handle(3)
    );
}

#[test]
fn a_bind_follows_how_its_pipeline_was_made() {
    use crate::backend::Atlas;
    use crate::draw_plan::{BindLayout, Binding as Bind};

    let plain = Bind {
        layout: BindLayout::Plain,
        push: Atlas::Grey,
        set: None,
    };
    let grey = Bind {
        layout: BindLayout::Glyph,
        push: Atlas::Grey,
        set: Some(Atlas::Grey),
    };
    let colour = Bind {
        layout: BindLayout::Glyph,
        push: Atlas::Color,
        set: Some(Atlas::Color),
    };
    let expected = |kind| match kind {
        Kind::Glyph => grey,
        Kind::ColorGlyph => colour,
        Kind::Shadow | Kind::Glass | Kind::Quad | Kind::Picture | Kind::Line => plain,
    };
    // Today's five pipelines and the two sets of the colour-only pass: `create_pipelines` gives
    // the glyph layout to the two glyph kinds and the plain one to the rest.
    let kinds = [
        Kind::Shadow,
        Kind::Quad,
        Kind::Line,
        Kind::Glyph,
        Kind::ColorGlyph,
    ];
    let sets = [
        PipelineSet::Interpolated,
        PipelineSet::Position,
        PipelineSet::Clamped,
    ];
    for set in sets {
        for kind in kinds {
            let bound = PipelineRef::Kind(set, kind).binding();
            assert_eq!(bound, expected(kind), "{set:?} {kind:?}");
        }
    }
    // `create_variants` picks the layout by `samples_atlas`, in every variant set.
    for variants in [&POSITION_VARIANTS[..], &CLAMPED_VARIANTS[..]] {
        for variant in variants {
            let bound = PipelineRef::Kind(PipelineSet::Position, variant.kind).binding();
            let layout = if variant.samples_atlas {
                BindLayout::Glyph
            } else {
                BindLayout::Plain
            };
            assert_eq!(bound.layout, layout, "{:?}", variant.kind);
        }
    }
    for variant in &PASS_B_VARIANTS {
        let pipeline = match variant.kind {
            Kind::Line => PipelineRef::Line(LineRoute::WithClipTest, RenderPassUse::ColourDepth),
            kind => PipelineRef::PassB(kind),
        };
        let layout = if variant.samples_atlas {
            BindLayout::Glyph
        } else {
            BindLayout::Plain
        };
        assert_eq!(pipeline.binding().layout, layout, "{:?}", variant.kind);
        assert_eq!(
            pipeline.binding(),
            expected(variant.kind),
            "{:?}",
            variant.kind
        );
    }
    // The lines of either pass and the flat opaque pipelines are made with the plain layout.
    for pass in [RenderPassUse::ColourOnly, RenderPassUse::ColourDepth] {
        for route in [LineRoute::WithClipTest, LineRoute::WithoutClipTest] {
            assert_eq!(PipelineRef::Line(route, pass).binding(), plain);
        }
        assert_eq!(PipelineRef::Opaque(pass).binding(), plain);
    }
}

#[test]
fn the_clamped_set_mirrors_the_position_set() {
    // The same kinds in the same order, through the same instance layouts and pipeline
    // layouts, each with its own shaders; the line comes last, as it has no position variant.
    assert_eq!(CLAMPED_VARIANTS.len(), POSITION_VARIANTS.len() + 1);
    for (clamped, position) in CLAMPED_VARIANTS.iter().zip(&POSITION_VARIANTS) {
        assert_eq!(clamped.kind, position.kind);
        assert_eq!(clamped.layout, position.layout, "{:?}", clamped.kind);
        assert_eq!(clamped.samples_atlas, position.samples_atlas);
        assert_ne!(clamped.words.vertex, position.words.vertex);
        assert_ne!(clamped.words.fragment, position.words.fragment);
    }
    let line = &CLAMPED_VARIANTS[POSITION_VARIANTS.len()];
    assert_eq!(line.kind, Kind::Line);
    assert_eq!(line.layout, &LINE_LAYOUT);
    assert!(!line.samples_atlas);
    assert_ne!(line.words.vertex, LINE.vertex);
    assert_ne!(line.words.fragment, LINE.fragment);
}

/// The scalar kind, component count and byte size of one attribute format of the opaque layout.
fn opaque_format_shape(format: VertexFormat) -> (naga::ScalarKind, u32, u32) {
    match format {
        U16X4 => (naga::ScalarKind::Uint, 4, 8),
        F4 => (naga::ScalarKind::Float, 4, 16),
        U1 => (naga::ScalarKind::Uint, 1, 4),
        other => panic!("unexpected attribute format {other:?}"),
    }
}

/// The scalar kind and component count of each `@location` input of `opaque.wgsl`'s `vs_main`,
/// by location.
fn opaque_shader_inputs() -> Vec<(u32, naga::ScalarKind, u32)> {
    let source = format!("{COMMON}\n{}", include_str!("../../../shaders/opaque.wgsl"));
    let module = naga::front::wgsl::parse_str(&source).expect("shader parses");
    let entry = module
        .entry_points
        .iter()
        .find(|e| e.name == "vs_main" && e.stage == ShaderStage::Vertex)
        .expect("vs_main");
    let mut inputs = Vec::new();
    for arg in &entry.function.arguments {
        let TypeInner::Struct { members, .. } = &module.types[arg.ty].inner else {
            continue;
        };
        for m in members {
            let Some(Binding::Location { location, .. }) = m.binding else {
                continue;
            };
            let (kind, count) = match &module.types[m.ty].inner {
                TypeInner::Scalar(scalar) => (scalar.kind, 1),
                TypeInner::Vector { size, scalar } => (scalar.kind, *size as u32),
                other => panic!("unexpected input type {other:?}"),
            };
            inputs.push((location, kind, count));
        }
    }
    inputs.sort_unstable_by_key(|input| input.0);
    inputs
}

#[test]
fn the_opaque_vertex_reads_32_bytes() {
    use crate::instances::OpaqueInstance;
    assert_eq!(size_of::<OpaqueInstance>(), 32);
    assert_eq!(OPAQUE_LAYOUT.stride, 32);
    // The Rust field offsets, written out: the rectangle first, the fill after it at a 4-byte
    // boundary, the sequence number after that, 4 bytes of padding last.
    assert_eq!(offset_of!(OpaqueInstance, rect), 0);
    assert_eq!(offset_of!(OpaqueInstance, fill), 8);
    assert_eq!(offset_of!(OpaqueInstance, sequence), 24);
    assert_eq!(
        OPAQUE_LAYOUT.attrs,
        [(U16X4, 0), (F4, 8), (U1, 24)],
        "rect, fill, sequence at locations 0, 1 and 2"
    );
    // Each attribute lies past the one before it and inside the stride.
    let mut end = 0;
    for &(format, offset) in OPAQUE_LAYOUT.attrs {
        let (_, _, bytes) = opaque_format_shape(format);
        assert!(offset >= end, "attribute at {offset} overlaps");
        assert_eq!(offset % 4, 0, "attribute at {offset} is not 4-byte aligned");
        end = offset + bytes as usize;
    }
    assert_eq!(end, 28, "28 bytes are read, the last 4 are padding");
    assert!(end <= OPAQUE_LAYOUT.stride);
    // The shader declares what the formats feed: location i reads attribute i's kind and width.
    let declared: Vec<_> = (0u32..)
        .zip(OPAQUE_LAYOUT.attrs)
        .map(|(location, &(format, _))| {
            let (kind, count, _) = opaque_format_shape(format);
            (location, kind, count)
        })
        .collect();
    assert_eq!(declared, opaque_shader_inputs());
}

/// Every attribute of every layout table, as the `vk::Format` the table held when the tables
/// named Vulkan formats directly: the pipelines see the same vertex input as before.
#[test]
fn every_vulkan_format_is_unchanged() {
    use super::pass_b::{
        COLOR_GLYPH_DEPTH_LAYOUT, LINE_DEPTH_LAYOUT, QUAD_DEPTH_LAYOUT, SHADOW_DEPTH_LAYOUT,
    };
    const F4: vk::Format = vk::Format::R32G32B32A32_SFLOAT;
    const F1: vk::Format = vk::Format::R32_SFLOAT;
    const U16X4: vk::Format = vk::Format::R16G16B16A16_UINT;
    const U1: vk::Format = vk::Format::R32_UINT;
    let held: [(&str, &InstanceLayout, &[vk::Format]); 10] = [
        ("shadow", &SHADOW_LAYOUT, &[F4, F4, F4, F1, F1]),
        ("quad", &QUAD_LAYOUT, &[F4, F4, F4, F4, F4, F1]),
        ("line", &LINE_LAYOUT, &[F4, F4, F4, F1]),
        ("glyph", &GLYPH_LAYOUT, &[F4, F4, F4, F4]),
        ("color glyph", &COLOR_GLYPH_LAYOUT, &[F4, F4, F4, F1, F1]),
        ("opaque", &OPAQUE_LAYOUT, &[U16X4, F4, U1]),
        (
            "shadow depth",
            &SHADOW_DEPTH_LAYOUT,
            &[F4, F4, F4, F1, F1, U1],
        ),
        (
            "quad depth",
            &QUAD_DEPTH_LAYOUT,
            &[F4, F4, F4, F4, F4, F1, U1],
        ),
        ("line depth", &LINE_DEPTH_LAYOUT, &[F4, F4, F4, F1, U1]),
        (
            "color glyph depth",
            &COLOR_GLYPH_DEPTH_LAYOUT,
            &[F4, F4, F4, F1, F1, U1],
        ),
    ];
    for (name, layout, formats) in held {
        let made: Vec<vk::Format> = layout.attrs.iter().map(|&(f, _)| vk_format(f)).collect();
        assert_eq!(made, formats, "{name}");
        let attributes = vertex_attributes(layout);
        let in_pipeline: Vec<vk::Format> = attributes.iter().map(|a| a.format).collect();
        assert_eq!(in_pipeline, formats, "{name}: the pipeline's attributes");
    }
}
