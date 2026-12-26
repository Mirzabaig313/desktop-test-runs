//! Checks the WGSL shaders against the Rust instance structs they read.
//!
//! The Vulkan pipelines feed each instance struct to the vertex shader as
//! per-instance attributes, so the shader's `@location` inputs must match the
//! struct's fields in order, size and offset. A mismatch here would draw
//! garbage on the device without any error, so it is caught on the host.

use std::mem::{offset_of, size_of};

use framebind_render::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, PictureInstance, QuadInstance,
    ShadowInstance,
};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{AddressSpace, Binding, Module, ShaderStage, TypeInner};

const COMMON: &str = include_str!("../shaders/common.wgsl");
const CLAMP: &str = include_str!("../shaders/clamp.wgsl");
const DEPTH: &str = include_str!("../shaders/depth.wgsl");
const ROUNDED_RECT: &str = include_str!("../shaders/rounded_rect.wgsl");

// How `build.rs` composes the depth variants of pass B: the same file.
#[path = "../shaders/compose.rs"]
mod compose;

// How `build.rs` composes the glass pass's backdrop variants: the same file.
#[path = "../shaders/backdrop.rs"]
mod backdrop;

/// The shaders `build.rs` also prepends `clamp.wgsl` to (its `WITH_CLAMP`).
const WITH_CLAMP: [&str; 4] = [
    "shadow_clamped",
    "quad_clamped",
    "glyph_clamped",
    "color_glyph_clamped",
];

/// What `build.rs` prepends to shader `name`: `common.wgsl`, `clamp.wgsl` for the shaders of
/// [`WITH_CLAMP`] and `rounded_rect.wgsl` for those of [`compose::WITH_ROUNDED_RECT`].
fn prelude_of(name: &str) -> String {
    let mut prelude = COMMON.to_owned();
    for (with, text) in [
        (&WITH_CLAMP[..], CLAMP),
        (&compose::WITH_ROUNDED_RECT[..], ROUNDED_RECT),
    ] {
        if with.contains(&name) {
            prelude = format!("{prelude}\n{text}");
        }
    }
    prelude
}

/// `body` of shader `name` after what `build.rs` prepends to it.
fn with_prelude(name: &str, body: &str) -> String {
    format!("{}\n{body}", prelude_of(name))
}

const SHADERS: [(&str, &str); 16] = [
    ("shadow", include_str!("../shaders/shadow.wgsl")),
    ("quad", include_str!("../shaders/quad.wgsl")),
    ("line", include_str!("../shaders/line.wgsl")),
    ("glyph", include_str!("../shaders/glyph.wgsl")),
    ("color_glyph", include_str!("../shaders/color_glyph.wgsl")),
    (
        "shadow_position",
        include_str!("../shaders/shadow_position.wgsl"),
    ),
    (
        "quad_position",
        include_str!("../shaders/quad_position.wgsl"),
    ),
    (
        "glyph_position",
        include_str!("../shaders/glyph_position.wgsl"),
    ),
    (
        "color_glyph_position",
        include_str!("../shaders/color_glyph_position.wgsl"),
    ),
    (
        "shadow_clamped",
        include_str!("../shaders/shadow_clamped.wgsl"),
    ),
    ("quad_clamped", include_str!("../shaders/quad_clamped.wgsl")),
    (
        "glyph_clamped",
        include_str!("../shaders/glyph_clamped.wgsl"),
    ),
    (
        "color_glyph_clamped",
        include_str!("../shaders/color_glyph_clamped.wgsl"),
    ),
    ("line_clamped", include_str!("../shaders/line_clamped.wgsl")),
    ("opaque", include_str!("../shaders/opaque.wgsl")),
    ("glass", include_str!("../shaders/glass.wgsl")),
];

/// Parses a shader the same way `build.rs` does: `common.wgsl` prepended, and `clamp.wgsl`
/// after it for the clamped shaders.
fn parse(name: &str) -> Module {
    let (_, body) = SHADERS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("unknown shader {name}"));
    let source = with_prelude(name, body);
    naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&source)))
}

/// One per-instance vertex attribute: (location, member name, byte size).
type Attribute = (u32, String, u32);

/// The `@location` inputs of `vs_main`, flattened out of any input struct and
/// sorted by location.
fn vertex_attributes(module: &Module) -> Vec<Attribute> {
    let entry = module
        .entry_points
        .iter()
        .find(|e| e.name == "vs_main" && e.stage == ShaderStage::Vertex)
        .expect("vertex entry point vs_main");
    let ctx = module.to_ctx();
    let mut attrs = Vec::new();
    for arg in &entry.function.arguments {
        match (&arg.binding, &module.types[arg.ty].inner) {
            (Some(Binding::Location { location, .. }), inner) => {
                attrs.push((
                    *location,
                    arg.name.clone().unwrap_or_default(),
                    inner.size(ctx),
                ));
            }
            (Some(Binding::BuiltIn(_)), _) => {}
            (None, TypeInner::Struct { members, .. }) => {
                for m in members {
                    if let Some(Binding::Location { location, .. }) = m.binding {
                        attrs.push((
                            location,
                            m.name.clone().unwrap_or_default(),
                            module.types[m.ty].inner.size(ctx),
                        ));
                    }
                }
            }
            (None, other) => panic!("unbound vertex input of type {other:?}"),
        }
    }
    attrs.sort_by_key(|a| a.0);
    attrs
}

/// Asserts the attributes are locations 0.. in the Rust field order, with
/// matching names, sizes and tightly packed offsets.
fn assert_matches(name: &str, attrs: &[Attribute], fields: &[(&str, usize, usize)], total: u32) {
    assert_matches_with_gap(name, attrs, fields, total, None);
}

/// [`assert_matches`] for an instance with one gap between two attributes: `gap` is the
/// offset where it starts and its size in bytes, which no attribute reads (the paint-order
/// number of a depth variant is read from there).
fn assert_matches_with_gap(
    name: &str,
    attrs: &[Attribute],
    fields: &[(&str, usize, usize)],
    total: u32,
    gap: Option<(usize, usize)>,
) {
    let got: Vec<(u32, &str, u32)> = attrs.iter().map(|(l, n, s)| (*l, n.as_str(), *s)).collect();
    let want: Vec<(u32, &str, u32)> = fields
        .iter()
        .enumerate()
        .map(|(i, (n, _, s))| (i as u32, *n, *s as u32))
        .collect();
    assert_eq!(got, want, "{name}: attributes differ from the Rust struct");

    let mut offset = 0usize;
    for (field, rust_offset, size) in fields {
        if let Some((at, bytes)) = gap.filter(|&(at, _)| at == offset) {
            offset = at + bytes;
        }
        assert_eq!(offset, *rust_offset, "{name}.{field}: offset");
        offset += size;
    }
    let sum: u32 = attrs.iter().map(|a| a.2).sum();
    assert_eq!(sum, total, "{name}: attribute bytes");
}

#[test]
fn every_shader_validates() {
    for (name, _) in SHADERS {
        let module = parse(name);
        Validator::new(ValidationFlags::all(), Capabilities::IMMEDIATES)
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}.wgsl does not validate: {e:?}"));
        for (entry, stage) in [
            ("vs_main", ShaderStage::Vertex),
            ("fs_main", ShaderStage::Fragment),
        ] {
            assert!(
                module
                    .entry_points
                    .iter()
                    .any(|e| e.name == entry && e.stage == stage),
                "{name}.wgsl lacks {entry}"
            );
        }
    }
}

#[test]
fn every_shader_declares_the_48_byte_push_constant() {
    for (name, _) in SHADERS {
        let module = parse(name);
        let sizes: Vec<u32> = module
            .global_variables
            .iter()
            .filter(|(_, g)| g.space == AddressSpace::Immediate)
            .map(|(_, g)| module.types[g.ty].inner.size(module.to_ctx()))
            .collect();
        assert_eq!(sizes, vec![48], "{name}.wgsl push constants");
    }
}

#[test]
fn quad_instance_attributes_match_rust_struct() {
    let attrs = vertex_attributes(&parse("quad"));
    let fields = [
        ("bounds", offset_of!(QuadInstance, bounds), 16),
        ("radii", offset_of!(QuadInstance, radii), 16),
        ("fill", offset_of!(QuadInstance, fill), 16),
        ("border", offset_of!(QuadInstance, border), 16),
        ("clip", offset_of!(QuadInstance, clip), 16),
        ("border_width", offset_of!(QuadInstance, border_width), 4),
    ];
    assert_matches("quad", &attrs, &fields, 84);
    assert!(84 <= size_of::<QuadInstance>());
}

#[test]
fn shadow_and_glyph_attributes_match_rust_structs() {
    let shadow = [
        ("bounds", offset_of!(ShadowInstance, bounds), 16),
        ("color", offset_of!(ShadowInstance, color), 16),
        ("clip", offset_of!(ShadowInstance, clip), 16),
        ("radius", offset_of!(ShadowInstance, radius), 4),
        ("blur", offset_of!(ShadowInstance, blur), 4),
    ];
    assert_matches("shadow", &vertex_attributes(&parse("shadow")), &shadow, 56);
    assert!(56 <= size_of::<ShadowInstance>());

    let glyph = [
        ("bounds", offset_of!(GlyphInstance, bounds), 16),
        ("uv", offset_of!(GlyphInstance, uv), 16),
        ("color", offset_of!(GlyphInstance, color), 16),
        ("clip", offset_of!(GlyphInstance, clip), 16),
    ];
    assert_matches("glyph", &vertex_attributes(&parse("glyph")), &glyph, 64);
    assert_eq!(size_of::<GlyphInstance>(), 64);
}

#[test]
fn color_glyph_attributes_match_rust_struct() {
    // The darken factor follows the paint-order number, which sits at byte 52 (the gap): it is
    // `ColorGlyphInstance`'s crate-private `color_factor`, 8 bytes past `opacity`.
    let fields = [
        ("bounds", offset_of!(ColorGlyphInstance, bounds), 16),
        ("uv", offset_of!(ColorGlyphInstance, uv), 16),
        ("clip", offset_of!(ColorGlyphInstance, clip), 16),
        ("opacity", offset_of!(ColorGlyphInstance, opacity), 4),
        (
            "color_factor",
            offset_of!(ColorGlyphInstance, opacity) + 8,
            4,
        ),
    ];
    let attrs = vertex_attributes(&parse("color_glyph"));
    let number = (offset_of!(ColorGlyphInstance, opacity) + 4, 4);
    assert_matches_with_gap("color_glyph", &attrs, &fields, 56, Some(number));
    assert_eq!(size_of::<ColorGlyphInstance>(), 64);
}

/// The struct alone: its public fields at the offsets the colour glyph's inputs use, with the
/// radii before the clip, and 80 bytes in all (the paint-order number, the darken factor and the
/// generation fill the last 16). `picture_inputs_follow_the_instance_layout` holds the picture
/// shaders' inputs to it.
#[test]
fn picture_instance_fields_keep_their_offsets() {
    let fields = [
        offset_of!(PictureInstance, bounds),
        offset_of!(PictureInstance, uv),
        offset_of!(PictureInstance, radii),
        offset_of!(PictureInstance, clip),
        offset_of!(PictureInstance, opacity),
    ];
    assert_eq!(fields, [0, 16, 32, 48, 64]);
    assert_eq!(size_of::<PictureInstance>(), 80);
}

#[test]
fn line_attributes_match_rust_struct() {
    let fields = [
        ("points", offset_of!(LineInstance, points), 16),
        ("color", offset_of!(LineInstance, color), 16),
        ("clip", offset_of!(LineInstance, clip), 16),
        ("half_width", offset_of!(LineInstance, half_width), 4),
    ];
    let attrs = vertex_attributes(&parse("line"));
    assert_matches("line", &attrs, &fields, 52);
    assert_eq!(size_of::<LineInstance>(), 64);
}

/// The glass surface's vertex inputs are `GlassInstance`'s bytes in order up to the opacity, with no
/// gap; the fallback, the paint-order number and the flags behind it are read by no shader. The
/// place and its origin are crate-private.
#[test]
fn glass_attributes_match_rust_struct() {
    let border_width = offset_of!(GlassInstance, border_width);
    let fallback = offset_of!(GlassInstance, fallback);
    let fields = [
        ("bounds", offset_of!(GlassInstance, bounds), 16),
        ("radii", offset_of!(GlassInstance, radii), 16),
        ("border", offset_of!(GlassInstance, border), 16),
        ("clip", offset_of!(GlassInstance, clip), 16),
        ("tone", offset_of!(GlassInstance, tone), 16),
        ("lens_rim", offset_of!(GlassInstance, lens_rim), 16),
        ("rim_c", offset_of!(GlassInstance, rim_c), 16),
        ("rim_mix", offset_of!(GlassInstance, rim_mix), 16),
        ("backdrop", offset_of!(GlassInstance, rim_mix) + 16, 16),
        ("border_width", border_width, 4),
        ("color_factor", border_width + 4, 4),
        ("backdrop_origin", border_width + 8, 4),
        ("opacity", offset_of!(GlassInstance, opacity), 4),
        ("sharp_read", border_width + 16, 4),
        ("blurred_read", border_width + 20, 4),
        ("blurred_bend", border_width + 24, 4),
    ];
    assert_eq!(offset_of!(GlassInstance, opacity), border_width + 12);
    assert_eq!(fallback, border_width + 28);
    let attributes = vertex_attributes(&parse("glass"));
    assert_matches("glass", &attributes, &fields, 172);
    assert_eq!(size_of::<GlassInstance>(), 208);
}

#[test]
fn glass_shader_is_flat_and_binds_its_target() {
    assert_flat_outputs("glass");
    // The atlas set's image and linear sampler: the set layout the glyphs' pipelines use holds it.
    assert_eq!(
        resource_bindings("glass", shader_source("glass")),
        [
            (0, 0, "backdrop_target".to_owned()),
            (0, 2, "linear_sampler".to_owned()),
            (0, 3, "light_blur".to_owned()),
            (0, 4, "wide_blurs".to_owned())
        ]
    );
}

/// The module of a backdrop variant, composed as `build.rs` composes it.
fn parse_backdrop(name: &str, base: &str) -> Module {
    let source = backdrop::backdrop_source(&prelude_of(base), shader_source(base));
    naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)))
}

/// Whether `module`'s `fs_main`, or a function it calls, reads the push block.
fn fragment_reads_push_block(module: &Module) -> bool {
    let info = Validator::new(ValidationFlags::all(), Capabilities::IMMEDIATES)
        .validate(module)
        .expect("a valid module");
    let fragment = module
        .entry_points
        .iter()
        .position(|e| e.name == "fs_main")
        .expect("fs_main");
    module
        .global_variables
        .iter()
        .filter(|(_, g)| g.space == AddressSpace::Immediate)
        .any(|(handle, _)| !info.get_entry_point(fragment)[handle].is_empty())
}

#[test]
fn a_backdrop_variant_draws_its_bases_instances() {
    for (name, base) in backdrop::BACKDROP_VARIANTS {
        let variant = parse_backdrop(name, base);
        // Its pipeline is fed as its base's: the same inputs, bindings and flat outputs.
        assert_eq!(
            vertex_attributes(&variant),
            vertex_attributes(&parse(base)),
            "{name}"
        );
        assert_eq!(
            bindings_of(&variant),
            resource_bindings(base, shader_source(base)),
            "{name}"
        );
        assert_flat_module(name, &variant);
        // Its fragment stage reads the map from the push block; no main-pass fragment stage reads
        // the block, so the main pass pushes it to the vertex stage alone.
        assert!(fragment_reads_push_block(&variant), "{name}");
        assert!(!fragment_reads_push_block(&parse(base)), "{base}");
    }
    assert!(!fragment_reads_push_block(&parse("glass")));
}

#[test]
fn a_picture_backdrop_draws_the_pictures_instances() {
    for (name, shader) in backdrop::BACKDROP_PICTURES {
        let (variant, base) = picture_modules()
            .into_iter()
            .find(|(variant, _)| variant.name == shader)
            .expect("a picture shader");
        let files = compose::PictureFiles {
            common: &backdrop::backdrop_prelude(COMMON),
            ..picture_files(variant)
        };
        let source = compose::picture_source(variant, &files);
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
        assert_eq!(
            vertex_attributes(&module),
            vertex_attributes(&base),
            "{name}"
        );
        assert_eq!(bindings_of(&module), bindings_of(&base), "{name}");
        assert_flat_module(name, &module);
        assert!(fragment_reads_push_block(&module), "{name}");
        assert!(!fragment_reads_push_block(&base), "{shader}");
    }
}

#[test]
fn the_variants_take_the_same_instance_inputs() {
    for base in ["shadow", "quad", "glyph", "color_glyph"] {
        let variant = format!("{base}_position");
        assert_eq!(
            vertex_attributes(&parse(&variant)),
            vertex_attributes(&parse(base)),
            "{variant}: the instance inputs differ from {base}'s"
        );
    }
}

#[test]
fn every_variant_output_is_flat() {
    // The position variants replace what today's shaders interpolate with flat values, so no
    // `@interpolate` other than `flat` may remain in a vertex output (an interpolated value is
    // the thing stage 0b removes). `line` keeps its own interpolation-free form.
    for base in ["shadow", "quad", "glyph", "color_glyph"] {
        assert_flat_outputs(&format!("{base}_position"));
    }
}

/// Fails when an output of `shader`'s `vs_main` is not `flat`.
fn assert_flat_outputs(shader: &str) {
    assert_flat_module(shader, &parse(shader));
}

/// Fails when an output of the `vs_main` of `module` (the shader `shader`) is not `flat`.
fn assert_flat_module(shader: &str, module: &Module) {
    let entry = module
        .entry_points
        .iter()
        .find(|e| e.name == "vs_main" && e.stage == ShaderStage::Vertex)
        .expect("vertex entry point vs_main");
    let result = entry.function.result.as_ref().expect("vs_main returns");
    let TypeInner::Struct { members, .. } = &module.types[result.ty].inner else {
        panic!("{shader}: vs_main returns no struct");
    };
    for m in members {
        if let Some(Binding::Location { interpolation, .. }) = &m.binding {
            assert_eq!(
                *interpolation,
                Some(naga::Interpolation::Flat),
                "{shader}: output {:?} is interpolated",
                m.name
            );
        }
    }
}

/// `(group, binding, name)` of every resource variable `source` of shader `name` declares,
/// sorted, the way `build.rs` parses it.
fn resource_bindings(name: &str, source: &str) -> Vec<(u32, u32, String)> {
    let source = with_prelude(name, source);
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    bindings_of(&module)
}

/// `(group, binding, name)` of every resource variable of `module`, sorted.
fn bindings_of(module: &Module) -> Vec<(u32, u32, String)> {
    let mut bindings: Vec<(u32, u32, String)> = module
        .global_variables
        .iter()
        .filter_map(|(_, g)| {
            let b = g.binding.as_ref()?;
            Some((b.group, b.binding, g.name.clone().unwrap_or_default()))
        })
        .collect();
    bindings.sort();
    bindings
}

fn shader_source(name: &str) -> &'static str {
    SHADERS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("unknown shader {name}"))
        .1
}

#[test]
fn the_variants_declare_the_same_bindings() {
    // A variant is created with its base's pipeline layout, so it must read the same
    // descriptor set: the same `@group` and `@binding` for the same names.
    for (base, atlas) in [
        ("shadow", false),
        ("quad", false),
        ("glyph", true),
        ("color_glyph", true),
    ] {
        let variant = format!("{base}_position");
        let want = resource_bindings(base, shader_source(base));
        assert_eq!(
            resource_bindings(&variant, shader_source(&variant)),
            want,
            "{variant}: the bindings differ from {base}'s"
        );
        // Not vacuous: the glyph kinds bind an atlas and its two samplers, the others nothing.
        assert_eq!(want.len(), if atlas { 3 } else { 0 }, "{base}");
    }
}

#[test]
fn a_changed_binding_is_seen() {
    // The comparison above can fail: the same source with one binding number changed reads
    // differently.
    let source = shader_source("glyph_position");
    let changed = source.replace(
        "@group(0) @binding(1) var atlas_sampler",
        "@group(0) @binding(2) var atlas_sampler",
    );
    assert_ne!(changed, source, "the binding line was not found");
    let name = "glyph_position";
    assert_ne!(
        resource_bindings(name, &changed),
        resource_bindings(name, source)
    );
    let moved = source.replace(
        "@group(0) @binding(0) var atlas",
        "@group(1) @binding(0) var atlas",
    );
    assert_ne!(moved, source);
    assert_ne!(
        resource_bindings(name, &moved),
        resource_bindings(name, source)
    );
}

const KINDS: [&str; 5] = ["shadow", "quad", "glyph", "color_glyph", "line"];

/// The shader a clamped variant of `kind` is the clamped form of: the position variant, or for
/// the line (which has none, as it computes from the position already) the line itself.
fn twin_of(kind: &str) -> String {
    if kind == "line" {
        "line".to_owned()
    } else {
        format!("{kind}_position")
    }
}

#[test]
fn clamped_variants_take_the_same_inputs() {
    // A clamped variant is created with its twin's pipeline layout and instance layout, so it
    // reads the same instance inputs, the same descriptor set and the same push constants
    // (`every_shader_declares_the_48_byte_push_constant` covers all of them), and its vertex
    // outputs are flat as the twin's are.
    for kind in KINDS {
        let (clamped, twin) = (format!("{kind}_clamped"), twin_of(kind));
        assert_eq!(
            vertex_attributes(&parse(&clamped)),
            vertex_attributes(&parse(&twin)),
            "{clamped}: the instance inputs differ from {twin}'s"
        );
        assert_eq!(
            resource_bindings(&clamped, shader_source(&clamped)),
            resource_bindings(&twin, shader_source(&twin)),
            "{clamped}: the bindings differ from {twin}'s"
        );
        assert_flat_outputs(&clamped);
    }
}

/// The lines of `fs_main` in `source`, from its `fn` to the closing brace at the start of a
/// line, without `//` comments.
fn fragment_stage(source: &str) -> String {
    let start = source.find("fn fs_main(").expect("a fragment stage");
    let body = &source[start..];
    let end = body.find("\n}").expect("fs_main is closed");
    body[..end]
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn no_clamped_fragment_stage_tests_the_clip() {
    for kind in KINDS {
        let clamped = fragment_stage(shader_source(&format!("{kind}_clamped")));
        for token in ["outside_clip", "discard", "clip"] {
            assert!(
                !clamped.contains(token),
                "{kind}_clamped: fs_main has {token}"
            );
        }
        // Not vacuous: the twin's fragment stage has what the search looks for.
        let twin = fragment_stage(shader_source(&twin_of(kind)));
        assert!(
            twin.contains("outside_clip") && twin.contains("discard"),
            "{kind}"
        );
    }
}

#[test]
fn the_opaque_shader_is_flat_and_binds_nothing() {
    // It is created with the plain pipeline layout (no descriptor set), its one fragment input
    // is flat, and its fragment stage returns the colour with no test and no blending maths.
    assert_flat_outputs("opaque");
    assert_eq!(resource_bindings("opaque", shader_source("opaque")), vec![]);
    let fragment = fragment_stage(shader_source("opaque"));
    for token in ["discard", "outside_clip", "clip"] {
        assert!(!fragment.contains(token), "opaque: fs_main has {token}");
    }
    // The vertex stage reads the rectangle, the fill and the sequence number, in that order.
    let attrs = vertex_attributes(&parse("opaque"));
    let names: Vec<(u32, &str)> = attrs.iter().map(|(l, n, _)| (*l, n.as_str())).collect();
    assert_eq!(names, [(0, "rect"), (1, "fill"), (2, "sequence")]);
}

/// The wrapper of each depth variant of pass B (`shaders/<name>.wgsl`).
const DEPTH_WRAPPERS: [(&str, &str); 7] = [
    ("quad_depth", include_str!("../shaders/quad_depth.wgsl")),
    ("shadow_depth", include_str!("../shaders/shadow_depth.wgsl")),
    ("glyph_depth", include_str!("../shaders/glyph_depth.wgsl")),
    (
        "color_glyph_depth",
        include_str!("../shaders/color_glyph_depth.wgsl"),
    ),
    (
        "line_clamped_depth",
        include_str!("../shaders/line_clamped_depth.wgsl"),
    ),
    ("line_depth", include_str!("../shaders/line_depth.wgsl")),
    ("glass_depth", include_str!("../shaders/glass_depth.wgsl")),
];

/// The source of depth variant `name`, composed as `build.rs` composes it.
fn depth_source(name: &str) -> String {
    let (_, base) = compose::DEPTH_VARIANTS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("unknown depth variant {name}"));
    let wrapper = DEPTH_WRAPPERS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no wrapper for {name}"))
        .1;
    let prelude = with_prelude(base, "");
    compose::depth_variant_source(name, &prelude, DEPTH, shader_source(base), wrapper)
}

fn parse_depth(name: &str) -> Module {
    let source = depth_source(name);
    naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&source)))
}

/// The depth variant list and the wrappers name the same seven.
#[test]
fn every_depth_variant_has_its_wrapper() {
    let listed: Vec<&str> = compose::DEPTH_VARIANTS.iter().map(|(n, _)| *n).collect();
    let wrappers: Vec<&str> = DEPTH_WRAPPERS.iter().map(|(n, _)| *n).collect();
    assert_eq!(listed, wrappers);
    assert_eq!(listed.len(), 7);
}

/// The most vertex inputs every Vulkan device takes (`maxVertexInputAttributes`).
const MIN_DEVICE_VERTEX_INPUTS: usize = 16;

#[test]
fn every_pass_b_shader_fits_every_device() {
    for (name, _) in compose::DEPTH_VARIANTS {
        let inputs = vertex_attributes(&parse_depth(name)).len();
        assert!(inputs <= MIN_DEVICE_VERTEX_INPUTS, "{name}: {inputs}");
    }
}

#[test]
fn every_depth_variant_validates_and_has_both_stages() {
    for (name, _) in compose::DEPTH_VARIANTS {
        let module = parse_depth(name);
        Validator::new(ValidationFlags::all(), Capabilities::IMMEDIATES)
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}.wgsl does not validate: {e:?}"));
        for (entry, stage) in [
            ("vs_main", ShaderStage::Vertex),
            ("fs_main", ShaderStage::Fragment),
        ] {
            assert!(
                module
                    .entry_points
                    .iter()
                    .any(|e| e.name == entry && e.stage == stage),
                "{name}.wgsl lacks {entry}"
            );
        }
        let sizes: Vec<u32> = module
            .global_variables
            .iter()
            .filter(|(_, g)| g.space == AddressSpace::Immediate)
            .map(|(_, g)| module.types[g.ty].inner.size(module.to_ctx()))
            .collect();
        assert_eq!(sizes, vec![48], "{name}.wgsl push constants");
    }
}

/// Where the paint-order number sits in each kind's instance: the four bytes after its last
/// attribute, in the padding (`sequence_offset` in `src/instances/mod.rs`), with the size of its
/// instance: `(variant, offset, instance size)`. The colour glyph's number is the exception:
/// its darken factor, the last attribute, is the four bytes after it.
const SEQUENCE_OFFSETS: [(&str, usize, usize); 4] = [
    (
        "quad_depth",
        offset_of!(QuadInstance, border_width) + 4,
        size_of::<QuadInstance>(),
    ),
    (
        "shadow_depth",
        offset_of!(ShadowInstance, blur) + 4,
        size_of::<ShadowInstance>(),
    ),
    (
        "color_glyph_depth",
        offset_of!(ColorGlyphInstance, opacity) + 4,
        size_of::<ColorGlyphInstance>(),
    ),
    (
        "line_depth",
        offset_of!(LineInstance, half_width) + 4,
        size_of::<LineInstance>(),
    ),
];

#[test]
fn a_depth_variant_adds_the_sequence_input() {
    // Each variant that reads a number from its instance has its base's attributes, then one
    // more `u32` at the next location, which the pipeline feeds from the `sequence` offset.
    for (name, base) in compose::DEPTH_VARIANTS {
        let mut want = vertex_attributes(&parse(base));
        let got = vertex_attributes(&parse_depth(name));
        if ["glyph_depth", "glass_depth"].contains(&name) {
            // The grey glyph has no spare bytes in its instance, and the glass surface no spare
            // attribute: their numbers come from a push constant.
            assert_eq!(got, want, "{name}: the inputs are the base's");
            continue;
        }
        let next = u32::try_from(want.len()).expect("a few attributes");
        want.push((next, "sequence".to_owned(), 4));
        assert_eq!(
            got, want,
            "{name}: the inputs are the base's and the number"
        );
    }
    // The number follows the base's attributes with nothing between (the colour glyph's sits
    // before its last attribute, the darken factor) and fits its instance.
    for (name, offset, instance_size) in SEQUENCE_OFFSETS {
        let (_, base) = compose::DEPTH_VARIANTS
            .iter()
            .find(|(n, _)| *n == name)
            .expect("listed");
        let end: u32 = vertex_attributes(&parse(base)).iter().map(|a| a.2).sum();
        // The colour glyph's last attribute, its darken factor, follows the number: the number
        // sits in the four bytes before it, so the attributes' sizes sum to the number's offset
        // plus the factor's four bytes.
        let attributes_after = if name == "color_glyph_depth" { 4 } else { 0 };
        assert_eq!(
            offset as u32 + attributes_after,
            end,
            "{name}: the number follows the attributes"
        );
        assert!(
            offset + 4 <= instance_size,
            "{name}: the number fits its instance"
        );
    }
}

#[test]
fn a_depth_variant_keeps_bindings_and_flat_outputs() {
    for (name, base) in compose::DEPTH_VARIANTS {
        assert_eq!(
            bindings_of(&parse_depth(name)),
            resource_bindings(base, shader_source(base)),
            "{name}: the bindings differ from {base}'s"
        );
        // The wrapper returns the base's varying struct, so the outputs stay flat.
        assert_flat_module(name, &parse_depth(name));
    }
}

#[test]
fn a_depth_variant_keeps_its_bases_fragment_stage() {
    // The clamped variants have no clip test; the clip-tested line keeps its test and its
    // discard. Either way the fragment stage is the base's text.
    for (name, base) in compose::DEPTH_VARIANTS {
        assert_eq!(
            fragment_stage(&depth_source(name)),
            fragment_stage(shader_source(base)),
            "{name}: the fragment stage differs from {base}'s"
        );
    }
    let clip_tested = fragment_stage(&depth_source("line_depth"));
    assert!(clip_tested.contains("outside_clip") && clip_tested.contains("discard"));
    let clamped = fragment_stage(&depth_source("line_clamped_depth"));
    assert!(!clamped.contains("outside_clip") && !clamped.contains("discard"));
}

#[test]
fn a_depth_variant_writes_its_numbers_depth() {
    // The wrapper writes the depth of the number it reads; the grey glyph reads the push
    // constant, the glass surface adds its slot to it, and the others read the new input.
    for (name, _) in compose::DEPTH_VARIANTS {
        let wrapper = DEPTH_WRAPPERS.iter().find(|(n, _)| *n == name).unwrap().1;
        let code: String = wrapper
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join(" ");
        let reads = match name {
            "glyph_depth" => "sequence_z(pc.sequence_base)",
            "glass_depth" => "sequence_z(pc.sequence_base + slot)",
            _ => "sequence_z(sequence)",
        };
        assert!(
            code.contains(&format!("out.position.z = {reads};")),
            "{name}: the depth is not written from the number"
        );
    }
}

/// Every glyph and colour-glyph shader of the four sets, today's, position, clamped and depth
/// (a depth variant is composed from the clamped one).
const GLYPH_SHADERS: [&str; 6] = [
    "glyph",
    "color_glyph",
    "glyph_position",
    "color_glyph_position",
    "glyph_clamped",
    "color_glyph_clamped",
];

const GLYPH_DEPTH_VARIANTS: [&str; 2] = ["glyph_depth", "color_glyph_depth"];

#[test]
fn the_glyph_shaders_declare_the_atlas_and_both_samplers() {
    // The set layout has the atlas image at binding 0, the nearest-texel sampler at 1 and the
    // linear sampler at 2 (`atlas_set_bindings` in `src/vulkan/pipelines/mod.rs`).
    let want = vec![
        (0, 0, "atlas".to_owned()),
        (0, 1, "atlas_sampler".to_owned()),
        (0, 2, "atlas_sampler_linear".to_owned()),
    ];
    for name in GLYPH_SHADERS {
        assert_eq!(resource_bindings(name, shader_source(name)), want, "{name}");
    }
    for name in GLYPH_DEPTH_VARIANTS {
        assert_eq!(bindings_of(&parse_depth(name)), want, "{name}");
    }
}

/// The names of the global variables the sampler argument of each image sample of `fs_main`
/// in `module` is, in order.
fn fragment_samplers(module: &Module) -> Vec<String> {
    let entry = module
        .entry_points
        .iter()
        .find(|e| e.name == "fs_main" && e.stage == ShaderStage::Fragment)
        .expect("fragment entry point fs_main");
    let expressions = &entry.function.expressions;
    expressions
        .iter()
        .filter_map(|(_, e)| match e {
            naga::Expression::ImageSample { sampler, .. } => Some(*sampler),
            _ => None,
        })
        .map(|handle| match &expressions[handle] {
            naga::Expression::GlobalVariable(g) => {
                module.global_variables[*g].name.clone().unwrap_or_default()
            }
            other => panic!("a sampler argument that is not a global: {other:?}"),
        })
        .collect()
}

#[test]
fn a_glyph_fragment_stage_samples_with_either_sampler() {
    // One branch per sampler: WGSL cannot `select` between sampler handles, so the stage holds
    // two samples, one with each sampler, and the flag picks one.
    let sorted = |mut names: Vec<String>| {
        names.sort();
        names
    };
    let want = ["atlas_sampler", "atlas_sampler_linear"];
    for name in GLYPH_SHADERS {
        assert_eq!(sorted(fragment_samplers(&parse(name))), want, "{name}");
    }
    for name in GLYPH_DEPTH_VARIANTS {
        assert_eq!(
            sorted(fragment_samplers(&parse_depth(name))),
            want,
            "{name}"
        );
    }
}

#[test]
fn a_glyph_vertex_stage_outputs_a_flat_scaled_flag() {
    // The flag is derived from the raw instance in the vertex stage, so the instance layout has
    // no new byte; it reaches the fragment stage as a flat `u32`.
    for name in GLYPH_SHADERS
        .iter()
        .map(|n| parse(n))
        .chain(GLYPH_DEPTH_VARIANTS.iter().map(|n| parse_depth(n)))
    {
        let entry = name
            .entry_points
            .iter()
            .find(|e| e.name == "vs_main" && e.stage == ShaderStage::Vertex)
            .expect("vertex entry point vs_main");
        let result = entry.function.result.as_ref().expect("vs_main returns");
        let TypeInner::Struct { members, .. } = &name.types[result.ty].inner else {
            panic!("vs_main returns no struct");
        };
        let flag = members
            .iter()
            .find(|m| m.name.as_deref() == Some("scaled"))
            .expect("an output named scaled");
        assert_eq!(
            name.types[flag.ty].inner,
            TypeInner::Scalar(naga::Scalar::U32)
        );
        assert!(matches!(
            flag.binding,
            Some(Binding::Location {
                interpolation: Some(naga::Interpolation::Flat),
                ..
            })
        ));
    }
}

// ---- Pictures ----------------------------------------------------------------------------------

/// The files `compose::picture_source` composes the picture shaders from, as `build.rs` reads
/// them, with the base file of `variant`.
fn picture_files(variant: &compose::PictureVariant) -> compose::PictureFiles<'static> {
    let base = match variant.base {
        "picture" => include_str!("../shaders/picture.wgsl"),
        "picture_position" => include_str!("../shaders/picture_position.wgsl"),
        "picture_clamped" => include_str!("../shaders/picture_clamped.wgsl"),
        other => panic!("unknown picture base {other}"),
    };
    compose::PictureFiles {
        common: COMMON,
        clamp: CLAMP,
        rounded_rect: ROUNDED_RECT,
        decode: include_str!("../shaders/picture_decode.wgsl"),
        shade: include_str!("../shaders/picture_shade.wgsl"),
        depth: DEPTH,
        base,
        wrapper: include_str!("../shaders/picture_depth.wgsl"),
    }
}

/// The module of each picture shader, composed as `build.rs` composes it, with its variant.
fn picture_modules() -> Vec<(&'static compose::PictureVariant, Module)> {
    compose::PICTURE_VARIANTS
        .iter()
        .map(|variant| {
            let source = compose::picture_source(variant, &picture_files(variant));
            let module = naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|e| panic!("{}: {}", variant.name, e.emit_to_string(&source)));
            (variant, module)
        })
        .collect()
}

/// The picture's attributes, `PictureInstance`'s fields in order: the colour glyph's with the
/// radii before the clip. The paint-order number sits at byte 68, between the opacity and the
/// darken factor, which is the crate-private `color_factor` at byte 72.
fn picture_fields() -> [(&'static str, usize, usize); 6] {
    let opacity = offset_of!(PictureInstance, opacity);
    [
        ("bounds", offset_of!(PictureInstance, bounds), 16),
        ("uv", offset_of!(PictureInstance, uv), 16),
        ("radii", offset_of!(PictureInstance, radii), 16),
        ("clip", offset_of!(PictureInstance, clip), 16),
        ("opacity", opacity, 4),
        ("color_factor", opacity + 8, 4),
    ]
}

#[test]
fn picture_inputs_follow_the_instance_layout() {
    let number = (offset_of!(PictureInstance, opacity) + 4, 4);
    let modules = picture_modules();
    assert_eq!(modules.len(), 8, "four variants in each of two forms");
    for (variant, module) in &modules {
        let name = variant.name;
        Validator::new(ValidationFlags::all(), Capabilities::IMMEDIATES)
            .validate(module)
            .unwrap_or_else(|e| panic!("{name} does not validate: {e:?}"));
        let mut attributes = vertex_attributes(module);
        if variant.depth {
            // The number, at byte 68, follows the base's six inputs as location 6.
            assert_eq!(
                attributes.pop(),
                Some((6, "sequence".to_owned(), 4)),
                "{name}"
            );
        }
        assert_matches_with_gap(name, &attributes, &picture_fields(), 72, Some(number));
        // The set of the glyph atlases: the image at 0, the nearest sampler at 1, the linear at 2.
        assert_eq!(
            bindings_of(module),
            [
                (0, 0, "picture_texture".to_owned()),
                (0, 1, "picture_sampler".to_owned()),
                (0, 2, "picture_sampler_linear".to_owned()),
            ],
            "{name}"
        );
        let sizes: Vec<u32> = module
            .global_variables
            .iter()
            .filter(|(_, g)| g.space == AddressSpace::Immediate)
            .map(|(_, g)| module.types[g.ty].inner.size(module.to_ctx()))
            .collect();
        assert_eq!(sizes, [48], "{name}: push constants");
        // The main pass pushes to the vertex stage alone: `size` reaches the fragments flat.
        assert!(!fragment_reads_push_block(module), "{name}");
        if variant.base != "picture" {
            assert_flat_module(name, module);
        }
    }
    assert_eq!(size_of::<PictureInstance>(), 80);
}

#[test]
fn a_picture_fragment_stage_tests_its_clip_unless_clamped() {
    for variant in &compose::PICTURE_VARIANTS {
        let source = compose::picture_source(variant, &picture_files(variant));
        let fragment = fragment_stage(&source);
        let tests_clip = fragment.contains("outside_clip") && fragment.contains("discard");
        let clamped = variant.base == "picture_clamped";
        assert_eq!(tests_clip, !clamped, "{}", variant.name);
        if clamped {
            assert!(!fragment.contains("clip"), "{}", variant.name);
        }
    }
}

/// The members of the push block that `module` reads anywhere: in an entry point or in a
/// function either calls.
fn push_members_read(module: &Module) -> Vec<String> {
    let (push, block) = module
        .global_variables
        .iter()
        .find(|(_, g)| g.space == AddressSpace::Immediate)
        .expect("a push block");
    let TypeInner::Struct { members, .. } = &module.types[block.ty].inner else {
        panic!("the push block is not a struct");
    };
    let functions = module
        .functions
        .iter()
        .map(|(_, f)| f)
        .chain(module.entry_points.iter().map(|e| &e.function));
    let mut read: Vec<String> = functions
        .flat_map(|f| {
            let expressions = &f.expressions;
            expressions.iter().filter_map(move |(_, e)| match e {
                naga::Expression::AccessIndex { base, index } => match expressions[*base] {
                    naga::Expression::GlobalVariable(g) if g == push => Some(*index),
                    _ => None,
                },
                _ => None,
            })
        })
        .map(|index| members[index as usize].name.clone().unwrap_or_default())
        .collect();
    read.sort();
    read.dedup();
    read
}

#[test]
fn no_picture_shader_reads_a_reserved_word() {
    // The reserved words of `common.wgsl` belong to later work; a picture reads the viewport (in
    // `to_clip`, and `snap_clip` when clamped) and the slot texture's size, nothing else.
    for (variant, module) in &picture_modules() {
        assert_eq!(
            push_members_read(module),
            ["atlas_size", "viewport"],
            "{}",
            variant.name
        );
    }
    // Not vacuous: the depth variant of a grey glyph reads its batch's number from the block.
    assert!(push_members_read(&parse_depth("glyph_depth")).contains(&"sequence_base".to_owned()));
}
