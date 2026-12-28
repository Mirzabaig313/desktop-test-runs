use super::*;
use crate::color::srgb_to_linear;
use crate::test_support::{normalise, wgsl_function};

// The composition that `build.rs` uses.
#[path = "../../../shaders/compose.rs"]
#[expect(
    dead_code,
    reason = "only the picture composition of the file is read here"
)]
mod compose;

fn picture_files(base: &str) -> compose::PictureFiles<'static> {
    let base = match base {
        "picture" => include_str!("../../../shaders/picture.wgsl"),
        "picture_position" => include_str!("../../../shaders/picture_position.wgsl"),
        "picture_clamped" => include_str!("../../../shaders/picture_clamped.wgsl"),
        other => panic!("unknown picture base {other}"),
    };
    compose::PictureFiles {
        common: include_str!("../../../shaders/common.wgsl"),
        clamp: include_str!("../../../shaders/clamp.wgsl"),
        rounded_rect: include_str!("../../../shaders/rounded_rect.wgsl"),
        decode: include_str!("../../../shaders/picture_decode.wgsl"),
        shade: include_str!("../../../shaders/picture_shade.wgsl"),
        depth: include_str!("../../../shaders/depth.wgsl"),
        base,
        wrapper: include_str!("../../../shaders/picture_depth.wgsl"),
    }
}

fn picture_source(name: &str) -> String {
    let variant = compose::PICTURE_VARIANTS
        .iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("no picture shader {name}"));
    compose::picture_source(variant, &picture_files(variant.base))
}

fn picture_words() -> Vec<(&'static str, ShaderModuleWords)> {
    let words = [UNORM, SRGB]
        .into_iter()
        .flat_map(|form| [form.interpolated, form.position, form.clamped, form.depth]);
    compose::PICTURE_VARIANTS
        .iter()
        .map(|v| v.name)
        .zip(words)
        .collect()
}

#[test]
fn picture_shaders_compile_to_spirv_and_msl() {
    let words = picture_words();
    for &(name, module) in &words {
        for stage in [module.vertex, module.fragment] {
            assert!(stage.len() > 5, "{name}: SPIR-V too short");
            assert_eq!(stage[0], 0x0723_0203, "{name}: SPIR-V magic");
            assert!(stage[1] <= 0x0001_0300, "{name}: SPIR-V version");
        }
    }
    let mut fragments: Vec<&[u32]> = words.iter().map(|(_, m)| m.fragment).collect();
    fragments.sort_unstable();
    fragments.dedup();
    assert_eq!(fragments.len(), 8, "eight distinct fragment stages");
    #[cfg(target_vendor = "apple")]
    for (name, text) in [
        (
            "picture_position",
            include_str!(concat!(env!("OUT_DIR"), "/picture_position.metal")),
        ),
        (
            "picture_position_srgb",
            include_str!(concat!(env!("OUT_DIR"), "/picture_position_srgb.metal")),
        ),
    ] {
        assert!(
            text.contains("vertex ") && text.contains(" vs_main("),
            "{name}"
        );
        assert!(
            text.contains("fragment ") && text.contains(" fs_main("),
            "{name}"
        );
    }
}

/// The shared functions of `picture_shade.wgsl`. The CPU replica in
/// `src/testing/reference/shaders.rs` copies them, so a change here has to be made there too.
const SHARED: [(&str, &str); 3] = [
    (
        "inset_texel",
        "fn inset_texel(texel: vec2<f32>, uv: vec4<f32>) -> vec2<f32> {
            let inset = min(uv.zw * 0.5, vec2<f32>(0.5));
            return min(max(texel, uv.xy + inset), uv.xy + uv.zw - inset);
        }",
    ),
    (
        "picture_sample",
        "fn picture_sample(at: vec2<f32>, scaled: u32) -> vec4<f32> {
            if scaled != 0u {
                return textureSampleLevel(picture_texture, picture_sampler_linear, at, 0.0);
            }
            return textureSampleLevel(picture_texture, picture_sampler, at, 0.0);
        }",
    ),
    (
        "picture_shade",
        "fn picture_shade(local: vec2<f32>, texel: vec2<f32>, flat: PictureFlat) -> vec4<f32> {
            let d = rounded_rect_distance(local, flat.half_size, corner_radius(local, flat.radii));
            let coverage = clamp(0.5 - d, 0.0, 1.0);
            let at = inset_texel(texel, flat.uv);
            let sample = picture_sample(at / flat.size, flat.scaled);
            let c = picture_decode(sample);
            return vec4<f32>(c.rgb * flat.color_factor, c.a) * flat.opacity * coverage;
        }",
    ),
];

/// The replica's are `color::srgb_to_linear` and `unpremultiplied_decode`.
const DECODE: [(&str, &str); 2] = [
    (
        "srgb_decode",
        "fn srgb_decode(c: f32) -> f32 {
            if c <= 0.04045 {
                return c / 12.92;
            }
            return pow((c + 0.055) / 1.055, 2.4);
        }",
    ),
    (
        "picture_decode",
        "fn picture_decode(s: vec4<f32>) -> vec4<f32> {
            if s.a <= 0.0 {
                return vec4<f32>(0.0);
            }
            let straight = min(s.rgb / s.a, vec3<f32>(1.0));
            return vec4<f32>(
                srgb_decode(straight.r) * s.a,
                srgb_decode(straight.g) * s.a,
                srgb_decode(straight.b) * s.a,
                s.a,
            );
        }",
    ),
];

/// `(base, vertex stage, fragment stage)`.
const STAGES: [(&str, &str, &str); 3] = [
    (
        "picture",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, picture: PictureInput) -> PictureVarying {
            let corner = unit_corner(vertex_index);
            var out: PictureVarying;
            out.position = to_clip(picture.bounds.xy + corner * picture.bounds.zw);
            out.local = (corner - 0.5) * picture.bounds.zw;
            out.texel = picture.uv.xy + corner * picture.uv.zw;
            out.half_size = picture.bounds.zw * 0.5;
            out.radii = picture.radii;
            out.uv = picture.uv;
            out.size = pc.atlas_size;
            out.clip = picture.clip;
            out.opacity = picture.opacity;
            out.color_factor = picture.color_factor;
            out.scaled = select(0u, 1u, any(picture.bounds.zw != picture.uv.zw));
            return out;
        }",
        "@fragment
        fn fs_main(in: PictureVarying) -> @location(0) vec4<f32> {
            if outside_clip(in.position.xy, in.clip) {
                discard;
            }
            let flat = PictureFlat(in.half_size, in.radii, in.uv, in.size, in.opacity, in.color_factor, in.scaled);
            return picture_shade(in.local, in.texel, flat);
        }",
    ),
    (
        "picture_position",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, picture: PictureInput) -> PictureVarying {
            let corner = unit_corner(vertex_index);
            var out: PictureVarying;
            out.position = to_clip(picture.bounds.xy + corner * picture.bounds.zw);
            out.bounds = picture.bounds;
            out.half_size = picture.bounds.zw * 0.5;
            out.centre = picture.bounds.xy + out.half_size;
            out.radii = picture.radii;
            out.uv = picture.uv;
            out.size = pc.atlas_size;
            out.clip = picture.clip;
            out.opacity = picture.opacity;
            out.color_factor = picture.color_factor;
            out.scaled = select(0u, 1u, any(picture.bounds.zw != picture.uv.zw));
            return out;
        }",
        "@fragment
        fn fs_main(in: PictureVarying) -> @location(0) vec4<f32> {
            let position = surface_px(in.position.xy);
            if outside_clip(position, in.clip) {
                discard;
            }
            let local = position - in.centre;
            let texel = in.uv.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv.zw;
            let flat = PictureFlat(in.half_size, in.radii, in.uv, in.size, in.opacity, in.color_factor, in.scaled);
            return picture_shade(local, texel, flat);
        }",
    ),
    (
        "picture_clamped",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, picture: PictureInput) -> PictureVarying {
            let corner = unit_corner(vertex_index);
            let snapped = snap_clip(picture.clip);
            let pixel = picture.bounds.xy + corner * picture.bounds.zw;
            var out: PictureVarying;
            out.position = to_clip(clamp(pixel, snapped.xy, snapped.xy + snapped.zw));
            out.bounds = picture.bounds;
            out.half_size = picture.bounds.zw * 0.5;
            out.centre = picture.bounds.xy + out.half_size;
            out.radii = picture.radii;
            out.uv = picture.uv;
            out.size = pc.atlas_size;
            out.opacity = picture.opacity;
            out.color_factor = picture.color_factor;
            out.scaled = select(0u, 1u, any(picture.bounds.zw != picture.uv.zw));
            return out;
        }",
        "@fragment
        fn fs_main(in: PictureVarying) -> @location(0) vec4<f32> {
            let position = in.position.xy;
            let local = position - in.centre;
            let texel = in.uv.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv.zw;
            let flat = PictureFlat(in.half_size, in.radii, in.uv, in.size, in.opacity, in.color_factor, in.scaled);
            return picture_shade(local, texel, flat);
        }",
    ),
];

#[test]
fn each_form_matches_its_cpu_replica() {
    let form_s_colour = normalise("let c = sample;");
    let form_u_colour = normalise("let c = picture_decode(sample);");
    for variant in &compose::PICTURE_VARIANTS {
        let (name, source) = (variant.name, picture_source(variant.name));
        let message = |f: &str| {
            format!(
                "{name}: fn {f} changed: update the picture replica in \
                 src/testing/reference/shaders.rs and this snapshot"
            )
        };
        for (f, snapshot) in SHARED {
            let mut want = normalise(snapshot);
            if variant.srgb {
                want = want.replace(&form_u_colour, &form_s_colour);
            }
            assert_eq!(wgsl_function(&source, f), want, "{}", message(f));
        }
        for (f, snapshot) in DECODE {
            if variant.srgb {
                assert!(!source.contains(&format!("fn {f}(")), "{name} holds {f}");
            } else {
                assert_eq!(
                    wgsl_function(&source, f),
                    normalise(snapshot),
                    "{}",
                    message(f)
                );
            }
        }
        let (_, vertex, fragment) = STAGES
            .iter()
            .find(|(base, ..)| *base == variant.base)
            .expect("each base has its stages");
        let vertex_name = if variant.depth { "vs_base" } else { "vs_main" };
        let want_vertex = normalise(vertex).replace(
            "@vertex fn vs_main(@builtin(vertex_index) vertex_index: u32,",
            &format!(
                "{}fn {vertex_name}({}vertex_index: u32,",
                if variant.depth { "" } else { "@vertex " },
                if variant.depth {
                    ""
                } else {
                    "@builtin(vertex_index) "
                }
            ),
        );
        assert_eq!(
            wgsl_function(&source, vertex_name),
            want_vertex,
            "{}",
            message("vs_main")
        );
        assert_eq!(
            wgsl_function(&source, "fs_main"),
            normalise(fragment),
            "{}",
            message("fs_main")
        );
    }
}

#[test]
fn the_decode_constants_are_the_replicas() {
    // Read from the snapshot, so changing the shader and the snapshot together still fails.
    let constants: Vec<f32> = DECODE[0]
        .1
        .split(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
        .filter(|token| token.contains('.') && token.len() > 1)
        .map(|token| token.parse().expect("a WGSL float literal"))
        .collect();
    let [edge, slope, offset, scale, gamma] = constants[..] else {
        panic!("srgb_decode's snapshot holds five constants, not {constants:?}");
    };
    let snapshot = |c: f32| {
        if c <= edge {
            c / slope
        } else {
            ((c + offset) / scale).powf(gamma)
        }
    };
    for step in 0..=4096u16 {
        let c = f32::from(step) / 4096.0;
        assert_eq!(srgb_to_linear(c).to_bits(), snapshot(c).to_bits(), "at {c}");
    }
}

/// Looks for an `OpExtInst` (12) that calls `Pow` (26) of the imported "GLSL.std.450".
fn calls_pow(words: &[u32]) -> bool {
    let name: Vec<u32> = b"GLSL.std.450\0\0\0\0"
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect();
    let mut glsl = None;
    let mut at = 5;
    while at < words.len() {
        let (count, opcode) = ((words[at] >> 16) as usize, words[at] & 0xffff);
        assert!(
            count > 0 && at + count <= words.len(),
            "malformed SPIR-V at word {at}"
        );
        let operands = &words[at + 1..at + count];
        match opcode {
            11 if operands[1..] == name[..] => glsl = Some(operands[0]),
            12 if Some(operands[2]) == glsl && operands[3] == 26 => return true,
            _ => {}
        }
        at += count;
    }
    false
}

#[test]
fn each_form_embeds_its_own_fragment_words() {
    for (form, decodes) in [(UNORM, true), (SRGB, false)] {
        for (stage, module) in [
            ("interpolated", form.interpolated),
            ("position", form.position),
            ("clamped", form.clamped),
            ("depth", form.depth),
        ] {
            assert_eq!(
                calls_pow(module.fragment),
                decodes,
                "{stage} of the form that decodes: {decodes}"
            );
        }
    }
}
