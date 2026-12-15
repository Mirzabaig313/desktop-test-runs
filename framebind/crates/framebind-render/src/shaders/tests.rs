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
/// recorded from the words the build writes with the 32-byte push constant block of
/// `common.wgsl`. Growing that block from 16 bytes changed every module: the struct type gained
/// four members and four offset decorations, and its id and the `u32` type's swapped.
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
    ("shadow", 4940075827794833973, 9579026999292661253),
    ("quad", 121003212370945000, 5029109198628195451),
    ("line", 3194906345369372464, 15103000489355006881),
    ("glyph", 15137663638509353305, 578051293875371895),
    ("color_glyph", 13919448783055301886, 13347809255685083485),
    ("shadow_position", 3535486557593765151, 6311738767733391301),
    ("quad_position", 5062079862840217113, 13387889827049800380),
    ("glyph_position", 15175192722869066816, 9747768289311474096),
    (
        "color_glyph_position",
        4354755600775404877,
        1272494905061417284,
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
/// `color_glyph` and `color_glyph_position` did (see [`EXISTING_WORD_HASHES`]).
const LATER_WORD_HASHES: [(&str, u64, u64); 6] = [
    ("shadow_clamped", 16638443128503111850, 13734896017565403791),
    ("quad_clamped", 8746979294819518052, 7086801561242754694),
    ("glyph_clamped", 13684078099881353660, 5731372713744843379),
    (
        "color_glyph_clamped",
        15324335638838512651,
        10425976694261669168,
    ),
    ("line_clamped", 2326812282001411354, 18266162034746828389),
    ("opaque", 16239082092426883442, 11924851171472833094),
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
