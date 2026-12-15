//! Entries for the fuzz targets in `fuzz/`: thin functions that take what Kotlin hands over and
//! call the private decoders. The module exists only when cargo-fuzz builds with
//! `--cfg fuzzing`, so the public-API list and the stable build never see it.

use framebind_core::ImeEdit;

use framebind_host::utf16::{self, MAX_TEXT_UNITS};

use crate::ime::{
    self, OP_COMMIT, OP_COMPOSE, OP_COMPOSE_REGION, OP_DELETE_SURROUNDING,
    OP_DELETE_SURROUNDING_CODE_POINTS, OP_RESET, OP_SET_SELECTION,
};

/// One `nativeImeEdit` call, checked against the contract of `ime::ime_edit`:
/// - an op that is not one of the twelve gives `None`;
/// - an op that takes counts (`a` and `b`) gives `None` when either is negative (a commit's or
///   compose's `a`, the cursor, may be);
/// - an op that takes no text gives the same answer whether text came with it or not (values an
///   op does not use are not looked at), and a text op without text is refused;
/// - a commit or compose has the text `decode_utf16` gives and the cursor `a`.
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

/// One string from Kotlin. A string that decodes encodes back to the same units, and one that
/// does not is too long or holds an unpaired surrogate.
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
