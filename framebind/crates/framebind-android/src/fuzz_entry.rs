//! Entries for the fuzz targets in `fuzz/`, built only with `--cfg fuzzing`.

use framebind_core::ImeEdit;
use framebind_core::image::{
    DecodeAsk, IMAGE_SIZE_STEP_PX, ImageHeader, MAX_DECODED_IMAGE_BYTES, MAX_SOURCE_PIXELS,
    MAX_SOURCE_SIDE_PX,
};

use framebind_host::utf16::{self, MAX_TEXT_UNITS};

use crate::image_decoder::plan::{self, Plan, Rows, Sides};
use crate::ime::{
    self, OP_COMMIT, OP_COMPOSE, OP_COMPOSE_REGION, OP_DELETE_SURROUNDING,
    OP_DELETE_SURROUNDING_CODE_POINTS, OP_RESET, OP_SET_SELECTION,
};
use crate::system_fonts::{chain, fonts_xml};

const LANGS: [Option<&str>; 4] = [None, Some("ja-JP"), Some("zh-Hant-HK"), Some("und")];

/// Parses `bytes` as an Android `fonts.xml`, checks the limits on what it gives, and builds a font
/// collection with a loader that finds no file, which must always fail.
pub fn fonts_xml(bytes: &[u8]) {
    let Ok(xml) = std::str::from_utf8(bytes) else {
        return;
    };
    let Ok(families) = fonts_xml::parse(xml) else {
        return;
    };
    assert!(families.len() <= fonts_xml::MAX_FAMILIES);
    for family in &families {
        assert!(family.fonts.len() <= fonts_xml::MAX_FONTS_PER_FAMILY);
        for font in &family.fonts {
            assert!(!font.file.is_empty() && font.file.len() <= fonts_xml::MAX_FILE_NAME);
        }
    }
    for lang in LANGS {
        let collection = chain::collection(xml, lang, |_| None::<Vec<u8>>);
        assert!(collection.is_err());
    }
}

/// One `nativeImeEdit` call. An unknown op and a negative count are refused, an op that takes no
/// text ignores one, and a commit or compose has the decoded text and the cursor `a`, which may be
/// negative.
pub fn ime_edit(op: i32, text: Option<&[u16]>, a: i32, b: i32) {
    let edit = ime::ime_edit(op, text, a, b);
    if !(OP_COMMIT..=OP_RESET).contains(&op) {
        assert!(edit.is_none());
    }
    let takes_counts = matches!(
        op,
        OP_COMPOSE_REGION
            | OP_DELETE_SURROUNDING
            | OP_DELETE_SURROUNDING_CODE_POINTS
            | OP_SET_SELECTION
    );
    if takes_counts && (a < 0 || b < 0) {
        assert!(edit.is_none());
    }
    if op == OP_COMMIT || op == OP_COMPOSE {
        let decoded = text.and_then(utf16::decode_utf16);
        match (op, edit, decoded) {
            (_, None, decoded) => assert!(decoded.is_none()),
            (OP_COMMIT, Some(ImeEdit::Commit { text, cursor }), Some(decoded))
            | (OP_COMPOSE, Some(ImeEdit::Compose { text, cursor }), Some(decoded)) => {
                assert!(text == decoded && cursor == a);
            }
            _ => panic!("a text op gave the wrong edit"),
        }
    } else {
        assert!(edit == ime::ime_edit(op, None, a, b));
    }
}

/// A string that decodes encodes back to the same units. One that does not is too long or holds an
/// unpaired surrogate.
pub fn decode_utf16(units: &[u16]) {
    match utf16::decode_utf16(units) {
        Some(text) => {
            assert!(units.len() <= MAX_TEXT_UNITS);
            assert!(text.encode_utf16().eq(units.iter().copied()));
        }
        None => assert!(
            units.len() > MAX_TEXT_UNITS
                || char::decode_utf16(units.iter().copied()).any(|c| c.is_err())
        ),
    }
}

/// One picture's numbers as a hostile file could make the platform answer them: the header's sides,
/// the ask, the sampled size, the smallest row stride and a result code. No accepted size passes
/// the ask, the source or a cap, and only a stride of 4 bytes a pixel gives rows.
pub fn image_plan(
    source: (i32, i32),
    ask: (u32, u32),
    sampled: (i32, i32),
    stride: usize,
    code: i32,
) {
    assert!(plan::check_result(code).is_ok() == (code == 0));
    let Ok(header) = plan::read_header(source) else {
        return;
    };
    assert!((1..=MAX_SOURCE_SIDE_PX).contains(&header.width_px()));
    assert!((1..=MAX_SOURCE_SIDE_PX).contains(&header.height_px()));
    assert!(header.pixels() <= MAX_SOURCE_PIXELS);

    let ask = DecodeAsk::new(ask.0, ask.1);
    let plan = Plan::new(header, ask);
    assert!(plan.sample() >= 1);
    check_output(plan.target(), header, ask, stride);
    assert!(plan.is_close(plan.target()));
    if let Some(sampled) = plan.allowed(sampled) {
        check_output(sampled, header, ask, stride);
        assert!(plan.is_close(sampled) == within_shortfall(sampled, plan.target()));
    }
}

/// The rule of `Plan::is_close`, worked out by addition instead of subtraction.
fn within_shortfall(sampled: Sides, target: Sides) -> bool {
    let reaches = |side: u32, target: u32| {
        let allowed = (IMAGE_SIZE_STEP_PX - 1).min(target / 8);
        u64::from(side) + u64::from(allowed) >= u64::from(target)
    };
    reaches(sampled.width_px(), target.width_px())
        && reaches(sampled.height_px(), target.height_px())
}

fn check_output(sides: Sides, source: ImageHeader, ask: DecodeAsk, stride: usize) {
    let (width, height) = (sides.width_px(), sides.height_px());
    assert!(width >= 1 && width <= source.width_px() && width <= ask.max_width_px());
    assert!(height >= 1 && height <= source.height_px() && height <= ask.max_height_px());
    let row = width as usize * 4;
    let len = row * height as usize;
    assert!(len <= MAX_DECODED_IMAGE_BYTES);
    let rows = Rows::new(sides, row).expect("a stride of 4 bytes a pixel fits");
    assert!(rows.stride() == row && rows.len() == len);
    assert!(Rows::new(sides, stride).is_ok() == (stride == row));
}
