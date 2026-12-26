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
            // Vulkan 1.1 accepts SPIR-V up to 1.3.
            assert!(
                words[1] <= 0x0001_0300,
                "{name}: SPIR-V version {:#x}",
                words[1]
            );
        }
    }
}

/// The FNV-1a 64 hash of SPIR-V `words` as little-endian bytes, the form `build.rs` writes.
fn words_hash(words: &[u32]) -> u64 {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    crate::hash::fnv1a_64(&bytes)
}

/// `(name, vertex hash, fragment hash)` of every shader that existed before the clamped set,
/// recorded from the words the build writes with the 48-byte push constant block of
/// `common.wgsl`. Growing that block changed every module both times, from 16 to 32 bytes and from
/// 32 to 48: the struct type gained members and their offset decorations.
///
/// With the 48 bytes came `surface_px` in `common.wgsl`, a function naga writes into every module:
/// the four position modules and `line` call it once and read the position from its result, which
/// is the position itself, and the others do not call it. The quads' two distance functions moved to
/// `rounded_rect.wgsl` with their text unchanged.
///
/// The words of the three shadow modules (`shadow`, `shadow_position`, `shadow_clamped`, whose
/// helper functions naga writes into both stages) are those with the straight-edge fast path;
/// no other module's changed with it.
///
/// The words of the four glyph and colour-glyph modules (`glyph`, `color_glyph`,
/// `glyph_position`, `color_glyph_position`) are those with the linear sampler of scaled glyphs:
/// a third binding, the flat `scaled` output of the vertex stage and a second sample in the
/// fragment stage. The five other modules (`shadow`, `quad`, `line`, `shadow_position`,
/// `quad_position`) have the words they had before it.
///
/// The words of `color_glyph` and `color_glyph_position` then moved once more, with the darken
/// factor: a fifth vertex input, `color_factor` at location 4, a flat output of the vertex stage
/// and a multiply of the colour in the fragment stage. No other module changed with it.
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

/// The SPIR-V opcodes that end a fragment's invocation: `OpKill`, `OpTerminateInvocation` and
/// `OpDemoteToHelperInvocation`.
const KILL_OPCODES: [u32; 3] = [252, 4416, 5380];

/// Whether `words` hold an instruction with one of [`KILL_OPCODES`]. The instructions follow the
/// five-word header; the first word of each holds its length in words (high 16 bits) and its
/// opcode (low 16 bits), so the walk skips operands and a literal that looks like an opcode is
/// not read as one.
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
    // Not vacuous: the position variants' and the line's fragment stages discard, in whatever
    // form naga writes.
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

/// Whether `words` hold an `OpDecorate ... BuiltIn <builtin>`. `OpDecorate` is opcode 71 with
/// operands (target, decoration, value) and the `BuiltIn` decoration is 11.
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
    // A fragment stage that kills or writes its own depth cannot take the early depth test, which
    // the opaque path is built on.
    assert!(!has_kill(OPAQUE.fragment), "a kill instruction");
    assert!(
        !decorates_builtin(OPAQUE.fragment, FRAG_DEPTH),
        "the fragment stage writes FragDepth"
    );
    // Not vacuous: the walker finds the position builtin the vertex stage writes (0) and
    // FragDepth in no stage, and sees a kill in a shader that has one.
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

/// `(name, vertex hash, fragment hash)` of the shaders added after [`EXISTING_WORD_HASHES`]'s
/// nine and before the depth variants: the five clamped ones and the opaque one. Taken from the
/// build that has the depth variants, after a sha256 comparison of all 30 `.spv` files of the
/// build before them against the same 30 files after: equal byte for byte. The pins hold the
/// words from then on; `build.rs` composes a variant from the same files without changing how
/// these are built. The words of `glyph_clamped` and `color_glyph_clamped` are those with the
/// linear sampler of scaled glyphs (see [`EXISTING_WORD_HASHES`]); the other four did not change
/// with it. The words of `color_glyph_clamped` moved once more with the darken factor, as those of
/// `color_glyph` and `color_glyph_position` did (see [`EXISTING_WORD_HASHES`]). All six moved with
/// the 48-byte block and `surface_px`, which none of them calls.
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

/// Each depth variant with the shader it is built on.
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
    // Only the clip-tested line discards; the clamped variants have no kill, and the variant
    // does not add one.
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
    // Pass B writes no depth; a variant's depth is the vertex stage's position, which the
    // depth test reads.
    for (name, variant, _) in DEPTH_VARIANT_BASES {
        assert!(
            !decorates_builtin(variant.fragment, FRAG_DEPTH),
            "{name}: FragDepth"
        );
        assert!(decorates_builtin(variant.vertex, 0), "{name}: no position");
    }
}
