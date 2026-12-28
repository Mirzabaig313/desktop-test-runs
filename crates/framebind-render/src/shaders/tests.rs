use super::*;

#[test]
fn spirv_is_embedded() {
    for (name, module) in [
        ("shadow", SHADOW),
        ("quad", QUAD),
        ("line", LINE),
        ("glyph", GLYPH),
        ("color_glyph", COLOR_GLYPH),
        ("shadow_position", SHADOW_POSITION),
        ("quad_position", QUAD_POSITION),
        ("glyph_position", GLYPH_POSITION),
        ("color_glyph_position", COLOR_GLYPH_POSITION),
        ("shadow_clamped", SHADOW_CLAMPED),
        ("quad_clamped", QUAD_CLAMPED),
        ("glyph_clamped", GLYPH_CLAMPED),
        ("color_glyph_clamped", COLOR_GLYPH_CLAMPED),
        ("line_clamped", LINE_CLAMPED),
        ("opaque", OPAQUE),
        ("quad_depth", QUAD_DEPTH),
        ("shadow_depth", SHADOW_DEPTH),
        ("glyph_depth", GLYPH_DEPTH),
        ("color_glyph_depth", COLOR_GLYPH_DEPTH),
        ("line_clamped_depth", LINE_CLAMPED_DEPTH),
        ("line_depth", LINE_DEPTH),
        ("blur_shrink", glass::BLUR_SHRINK),
        ("blur_down", glass::BLUR_DOWN),
        ("blur_up", glass::BLUR_UP),
        ("glass", glass::GLASS),
        ("glass_depth", glass::GLASS_DEPTH),
        ("shadow_backdrop", glass::BACKDROP[0]),
        ("quad_backdrop", glass::BACKDROP[1]),
        ("line_backdrop", glass::BACKDROP[2]),
        ("glyph_backdrop", glass::BACKDROP[3]),
        ("color_glyph_backdrop", glass::BACKDROP[4]),
        (
            "picture_backdrop",
            glass::picture_backdrop(PictureForm::Unorm),
        ),
        (
            "picture_backdrop_srgb",
            glass::picture_backdrop(PictureForm::Srgb),
        ),
    ] {
        for words in [module.vertex, module.fragment] {
            assert!(words.len() > 5, "{name}: SPIR-V too short");
            assert_eq!(words[0], 0x0723_0203, "{name}: SPIR-V magic");
            assert!(
                words[1] <= 0x0001_0300,
                "{name}: SPIR-V version {:#x}",
                words[1]
            );
        }
    }
}

/// Hashes the words as the little-endian bytes that `build.rs` writes.
fn words_hash(words: &[u32]) -> u64 {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    crate::hash::fnv1a_64(&bytes)
}

/// `(name, vertex hash, fragment hash)`. A change here means that naga or a shader now produces
/// other SPIR-V. Update the hashes only when that was intended.
const EXISTING_WORD_HASHES: [(&str, u64, u64); 9] = [
    ("shadow", 937141965969906382, 2206369359114388124),
    ("quad", 14765817582434058790, 592516539047157586),
    ("line", 4197762342853681289, 6813973789582802044),
    ("glyph", 14528769963427667550, 6472760462183303899),
    ("color_glyph", 9308525000624159377, 1810951435680407390),
    (
        "shadow_position",
        14720924733366567864,
        17469853118453069108,
    ),
    ("quad_position", 6460950015163030813, 16824643692159213948),
    ("glyph_position", 3474650657056246119, 2721678878805609229),
    (
        "color_glyph_position",
        13664511389065008686,
        2195848104768152551,
    ),
];

#[test]
fn existing_spirv_words_are_unchanged() {
    let modules = [
        SHADOW,
        QUAD,
        LINE,
        GLYPH,
        COLOR_GLYPH,
        SHADOW_POSITION,
        QUAD_POSITION,
        GLYPH_POSITION,
        COLOR_GLYPH_POSITION,
    ];
    let actual: Vec<(&str, u64, u64)> = EXISTING_WORD_HASHES
        .iter()
        .zip(modules)
        .map(|((name, _, _), m)| (*name, words_hash(m.vertex), words_hash(m.fragment)))
        .collect();
    assert_eq!(
        actual,
        EXISTING_WORD_HASHES.to_vec(),
        "a shader's SPIR-V words changed; the actual hashes are the left side"
    );
}

#[test]
fn a_variant_is_not_its_base() {
    for (name, variant, base) in [
        ("shadow", SHADOW_POSITION, SHADOW),
        ("quad", QUAD_POSITION, QUAD),
        ("glyph", GLYPH_POSITION, GLYPH),
        ("color_glyph", COLOR_GLYPH_POSITION, COLOR_GLYPH),
    ] {
        assert_ne!(variant.vertex, base.vertex, "{name}: vertex stage");
        assert_ne!(variant.fragment, base.fragment, "{name}: fragment stage");
    }
}

/// `OpKill`, `OpTerminateInvocation` and `OpDemoteToHelperInvocation`.
const KILL_OPCODES: [u32; 3] = [252, 4416, 5380];

/// An instruction's first word holds its length in the high 16 bits and its opcode in the low 16.
/// The header has five words.
fn has_kill(words: &[u32]) -> bool {
    let mut at = 5;
    while at < words.len() {
        let (length, opcode) = ((words[at] >> 16) as usize, words[at] & 0xFFFF);
        if KILL_OPCODES.contains(&opcode) {
            return true;
        }
        assert!(length > 0, "an instruction of length 0 at word {at}");
        at += length;
    }
    false
}

#[test]
fn no_clamped_fragment_word_kills_the_fragment() {
    for (name, module) in [
        ("shadow_clamped", SHADOW_CLAMPED),
        ("quad_clamped", QUAD_CLAMPED),
        ("glyph_clamped", GLYPH_CLAMPED),
        ("color_glyph_clamped", COLOR_GLYPH_CLAMPED),
        ("line_clamped", LINE_CLAMPED),
    ] {
        assert!(!has_kill(module.fragment), "{name}: a kill instruction");
    }
    for (name, module) in [
        ("line", LINE),
        ("shadow_position", SHADOW_POSITION),
        ("quad_position", QUAD_POSITION),
        ("glyph_position", GLYPH_POSITION),
        ("color_glyph_position", COLOR_GLYPH_POSITION),
    ] {
        assert!(has_kill(module.fragment), "{name}: no kill instruction");
    }
}

#[test]
fn a_backdrop_variant_is_not_its_base() {
    let bases = [
        SHADOW_POSITION,
        QUAD_POSITION,
        LINE,
        GLYPH_POSITION,
        COLOR_GLYPH_POSITION,
    ];
    let pictures = [
        (PictureForm::Unorm, pictures::UNORM),
        (PictureForm::Srgb, pictures::SRGB),
    ];
    let pictures = pictures.map(|(form, of)| (glass::picture_backdrop(form), of.position));
    let others = glass::BACKDROP.into_iter().zip(bases);
    for (i, (variant, base)) in others.chain(pictures).enumerate() {
        assert_ne!(variant.vertex, base.vertex, "{i}: vertex stage");
        assert_ne!(variant.fragment, base.fragment, "{i}: fragment stage");
    }
    assert_ne!(pictures[0].0.fragment, pictures[1].0.fragment, "the decode");
}

#[test]
fn a_clamped_shader_is_not_its_twin() {
    for (name, clamped, twin) in [
        ("shadow", SHADOW_CLAMPED, SHADOW_POSITION),
        ("quad", QUAD_CLAMPED, QUAD_POSITION),
        ("glyph", GLYPH_CLAMPED, GLYPH_POSITION),
        ("color_glyph", COLOR_GLYPH_CLAMPED, COLOR_GLYPH_POSITION),
        ("line", LINE_CLAMPED, LINE),
    ] {
        assert_ne!(clamped.vertex, twin.vertex, "{name}: vertex stage");
        assert_ne!(clamped.fragment, twin.fragment, "{name}: fragment stage");
    }
}

/// Looks for `OpDecorate` (71) with the `BuiltIn` decoration (11).
fn decorates_builtin(words: &[u32], builtin: u32) -> bool {
    let mut at = 5;
    while at < words.len() {
        let (length, opcode) = ((words[at] >> 16) as usize, words[at] & 0xFFFF);
        assert!(length > 0, "an instruction of length 0 at word {at}");
        if opcode == 71 && length >= 4 && words[at + 2] == 11 && words[at + 3] == builtin {
            return true;
        }
        at += length;
    }
    false
}

/// `BuiltIn FragDepth`.
const FRAG_DEPTH: u32 = 22;

#[test]
fn the_opaque_fragment_stage_is_flat() {
    // Either would turn off the early depth test, which the opaque path relies on.
    assert!(!has_kill(OPAQUE.fragment), "a kill instruction");
    assert!(
        !decorates_builtin(OPAQUE.fragment, FRAG_DEPTH),
        "the fragment stage writes FragDepth"
    );
    assert!(decorates_builtin(OPAQUE.vertex, 0));
    assert!(has_kill(QUAD_POSITION.fragment));
}

#[test]
fn the_opaque_shader_is_none_of_the_others() {
    for (name, other) in [
        ("quad", QUAD),
        ("quad_position", QUAD_POSITION),
        ("quad_clamped", QUAD_CLAMPED),
        ("line", LINE),
    ] {
        assert_ne!(OPAQUE.vertex, other.vertex, "{name}: vertex stage");
        assert_ne!(OPAQUE.fragment, other.fragment, "{name}: fragment stage");
    }
}

/// The clamped shaders and the opaque one, as in [`EXISTING_WORD_HASHES`].
const LATER_WORD_HASHES: [(&str, u64, u64); 6] = [
    ("shadow_clamped", 15618121749329389238, 9559433484514674261),
    ("quad_clamped", 4929722457207180579, 11939050758731975319),
    ("glyph_clamped", 9575922820629227374, 2368063225500715897),
    (
        "color_glyph_clamped",
        2775259040822983289,
        1044989511505997663,
    ),
    ("line_clamped", 12992714491461186201, 17267444148166396462),
    ("opaque", 7479745895810081513, 9721494240971091233),
];

#[test]
fn the_clamped_and_opaque_words_are_unchanged() {
    let modules = [
        SHADOW_CLAMPED,
        QUAD_CLAMPED,
        GLYPH_CLAMPED,
        COLOR_GLYPH_CLAMPED,
        LINE_CLAMPED,
        OPAQUE,
    ];
    let actual: Vec<(&str, u64, u64)> = LATER_WORD_HASHES
        .iter()
        .zip(modules)
        .map(|((name, _, _), m)| (*name, words_hash(m.vertex), words_hash(m.fragment)))
        .collect();
    assert_eq!(
        actual,
        LATER_WORD_HASHES.to_vec(),
        "a shader's SPIR-V words changed; the actual hashes are the left side"
    );
}

/// Each depth variant with its base.
const DEPTH_VARIANT_BASES: [(&str, ShaderModuleWords, ShaderModuleWords); 6] = [
    ("quad_depth", QUAD_DEPTH, QUAD_CLAMPED),
    ("shadow_depth", SHADOW_DEPTH, SHADOW_CLAMPED),
    ("glyph_depth", GLYPH_DEPTH, GLYPH_CLAMPED),
    ("color_glyph_depth", COLOR_GLYPH_DEPTH, COLOR_GLYPH_CLAMPED),
    ("line_clamped_depth", LINE_CLAMPED_DEPTH, LINE_CLAMPED),
    ("line_depth", LINE_DEPTH, LINE),
];

#[test]
fn a_depth_variant_is_not_its_base() {
    for (name, variant, base) in DEPTH_VARIANT_BASES {
        assert_ne!(variant.vertex, base.vertex, "{name}: vertex stage");
    }
}

#[test]
fn a_depth_variant_keeps_its_bases_fragment_kill() {
    for (name, variant, base) in DEPTH_VARIANT_BASES {
        assert_eq!(
            has_kill(variant.fragment),
            has_kill(base.fragment),
            "{name}: kill instruction"
        );
    }
    assert!(has_kill(LINE_DEPTH.fragment), "the clip test stays");
    assert!(!has_kill(LINE_CLAMPED_DEPTH.fragment));
}

#[test]
fn no_depth_variant_writes_its_own_fragment_depth() {
    // The depth test reads the depth from the vertex stage's position.
    for (name, variant, _) in DEPTH_VARIANT_BASES {
        assert!(
            !decorates_builtin(variant.fragment, FRAG_DEPTH),
            "{name}: FragDepth"
        );
        assert!(decorates_builtin(variant.vertex, 0), "{name}: no position");
    }
}
