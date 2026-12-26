//! The MSL text: the prelude that swaps `to_clip`, and the slots naga writes for the bindings.

use super::super::glass::{BACKDROP_MSL, GLASS_MSL};
use super::super::pipelines::{self, MSL_SOURCES, layout_of, slots};
use crate::scene::{Kind, kind_index};
use crate::test_support::{COMMON_WGSL as COMMON, wgsl_function};

#[path = "../../../shaders/msl.rs"]
mod prelude;

/// The WGSL files whose fragment stage samples the atlas.
const GLYPH_WGSL: [&str; 2] = [
    include_str!("../../../shaders/glyph_position.wgsl"),
    include_str!("../../../shaders/color_glyph_position.wgsl"),
];

#[test]
fn msl_prelude_changes_only_to_clip() {
    let prelude = prelude::msl_prelude(COMMON);
    assert_eq!(prelude.matches(prelude::METAL_TO_CLIP).count(), 1);
    assert_eq!(
        prelude.replacen(prelude::METAL_TO_CLIP, prelude::VULKAN_TO_CLIP, 1),
        COMMON
    );
    assert_ne!(
        wgsl_function(&prelude, "to_clip"),
        wgsl_function(COMMON, "to_clip")
    );
}

#[test]
fn glass_shaders_use_the_slot_table() {
    let target = slot_text("texture", slots::ATLAS_TEXTURE);
    let linear = slot_text("sampler", slots::LINEAR_SAMPLER);
    let push = slot_text("buffer", slots::PUSH_BUFFER);
    let fragment = parameters(GLASS_MSL, "fs_main");
    assert!(fragment.contains(&target) && fragment.contains(&linear));
    assert!(
        !fragment.contains("[[buffer("),
        "the main pass pushes to the vertex stage alone"
    );
    assert!(parameters(GLASS_MSL, "vs_main").contains(&push));
    for (kind, source) in BACKDROP_MSL {
        for stage in ["vs_main", "fs_main"] {
            assert!(
                parameters(source, stage).contains(&push),
                "{kind:?} {stage}"
            );
        }
        // Metal's clip space is y-up: the backdrop's `to_clip` keeps the flip.
        assert!(source.contains(", -(clip"), "{kind:?}: the clip y");
        let sampled = matches!(kind, Kind::Picture | Kind::Glyph | Kind::ColorGlyph);
        let fragment = parameters(source, "fs_main");
        for slot in [
            &target,
            &linear,
            &slot_text("sampler", slots::NEAREST_SAMPLER),
        ] {
            assert_eq!(fragment.contains(slot), sampled, "{kind:?}: {slot}");
        }
    }
}

#[test]
#[should_panic(expected = "to_clip")]
fn an_edited_to_clip_fails_the_prelude() {
    prelude::msl_prelude(&COMMON.replace("* 2.0 - 1.0", "* 2.0 - 1.0 + 0.0"));
}

/// The parameter list of MSL function `name`, from its opening parenthesis to the `) {` that
/// ends it.
fn parameters<'a>(source: &'a str, name: &str) -> &'a str {
    let head = format!(" {name}(");
    let start = source
        .find(&head)
        .unwrap_or_else(|| panic!("no function {name} in the MSL"));
    let rest = &source[start..];
    let end = rest
        .find(") {")
        .unwrap_or_else(|| panic!("the parameters of {name} are not closed"));
    &rest[..end]
}

fn slot_text(attribute: &str, slot: u8) -> String {
    format!("[[{attribute}({slot})]]")
}

#[test]
fn msl_slots_match_the_slot_table() {
    let names: Vec<&str> = MSL_SOURCES.iter().map(|(_, name, _)| *name).collect();
    assert_eq!(names, prelude::MSL_SHADERS);
    let kinds: Vec<usize> = MSL_SOURCES
        .iter()
        .map(|(kind, ..)| kind_index(*kind))
        .collect();
    assert!(kinds.is_sorted(), "the ring's kind order: {kinds:?}");
    for &(kind, name, source) in &MSL_SOURCES {
        let count = layout_of(kind).attrs.len();
        assert_eq!(source.matches("[[attribute(").count(), count, "{name}");
        for slot in 0..count as u8 {
            let marker = slot_text("attribute", slot);
            assert_eq!(source.matches(&marker).count(), 1, "{name}: {marker}");
        }
        let vertex = parameters(source, "vs_main");
        assert!(vertex.contains("[[stage_in]]"), "{name}: vs_main stage_in");
        assert!(
            vertex.contains(&slot_text("buffer", slots::PUSH_BUFFER)),
            "{name}: vs_main push buffer"
        );
        assert_eq!(vertex.matches("[[buffer(").count(), 1, "{name}: vs_main");
        assert!(
            !vertex.contains(&slot_text("buffer", slots::INSTANCE_BUFFER)),
            "{name}: the instance buffer is stage_in, not a buffer argument"
        );
        let fragment = parameters(source, "fs_main");
        assert!(!fragment.contains("[[buffer("), "{name}: fs_main buffer");
        let samples = matches!(kind, Kind::Glyph | Kind::ColorGlyph);
        for (attribute, slot) in [
            ("texture", slots::ATLAS_TEXTURE),
            ("sampler", slots::NEAREST_SAMPLER),
            ("sampler", slots::LINEAR_SAMPLER),
        ] {
            assert_eq!(
                fragment.contains(&slot_text(attribute, slot)),
                samples,
                "{name}: fs_main {attribute} {slot}"
            );
        }
        if !samples {
            assert!(!fragment.contains("[[texture("), "{name}: fs_main texture");
            assert!(!fragment.contains("[[sampler("), "{name}: fs_main sampler");
        }
    }
    for wgsl in GLYPH_WGSL {
        for binding in [
            slots::ATLAS_BINDING,
            slots::NEAREST_BINDING,
            slots::LINEAR_BINDING,
        ] {
            assert!(wgsl.contains(&format!("@group(0) @binding({binding})")));
        }
    }
}

#[test]
fn glass_msl_binds_its_three_targets() {
    // The half-size backdrop, the light blur and the wide blurs, each at its slot, from the WGSL
    // bindings the slot table names.
    for slot in [
        slots::ATLAS_TEXTURE,
        slots::LIGHT_BLUR_TEXTURE,
        slots::WIDE_BLURS_TEXTURE,
    ] {
        assert!(
            GLASS_MSL.contains(&slot_text("texture", slot)),
            "texture {slot}"
        );
    }
    let wgsl = include_str!("../../../shaders/glass.wgsl");
    for (binding, name) in [
        (slots::LIGHT_BLUR_BINDING, "light_blur"),
        (slots::WIDE_BLURS_BINDING, "wide_blurs"),
    ] {
        assert!(wgsl.contains(&format!("@group(0) @binding({binding}) var {name}")));
    }
}

/// The MSL of the picture shaders, `(name, text)`, as `build.rs` writes it: form U's, which the
/// backend draws with, and form S's, which only the tests embed.
pub(super) const PICTURE_MSL: [(&str, &str); 2] = [
    ("picture_position", pipelines::PICTURE_MSL),
    (
        "picture_position_srgb",
        include_str!(concat!(env!("OUT_DIR"), "/picture_position_srgb.metal")),
    ),
];

#[test]
fn picture_msl_uses_the_slot_table() {
    assert_eq!(
        PICTURE_MSL.map(|(name, _)| name),
        prelude::MSL_PICTURE_SHADERS
    );
    let count = layout_of(Kind::Picture).attrs.len();
    assert_eq!(count, 6);
    for (name, source) in PICTURE_MSL {
        for slot in 0..count as u8 {
            let marker = slot_text("attribute", slot);
            assert_eq!(source.matches(&marker).count(), 1, "{name}: {marker}");
        }
        assert_eq!(source.matches("[[attribute(").count(), count, "{name}");
        let vertex = parameters(source, "vs_main");
        assert!(vertex.contains("[[stage_in]]"), "{name}: vs_main stage_in");
        assert!(
            vertex.contains(&slot_text("buffer", slots::PUSH_BUFFER)),
            "{name}: vs_main push buffer"
        );
        let fragment = parameters(source, "fs_main");
        for (attribute, slot) in [
            ("texture", slots::ATLAS_TEXTURE),
            ("sampler", slots::NEAREST_SAMPLER),
            ("sampler", slots::LINEAR_SAMPLER),
        ] {
            assert!(
                fragment.contains(&slot_text(attribute, slot)),
                "{name}: fs_main {attribute} {slot}"
            );
        }
        assert!(
            !fragment.contains("[[buffer("),
            "{name}: the main pass pushes to the vertex stage alone"
        );
        // Metal's clip space is y-up: the prelude's `to_clip` is in.
        assert!(source.contains(", -(clip_1.y)"), "{name}: the clip y");
    }
    // Form S has no decode; form U has it.
    assert!(PICTURE_MSL[0].1.contains("srgb_decode"));
    assert!(!PICTURE_MSL[1].1.contains("srgb_decode"));
}
