//! The text store's pure parts, over call sequences as a text service makes them. The sequences
//! are written by hand: none is recorded from a Windows run.

use super::*;

mod composition;
mod lock;

#[test]
fn a_range_is_checked_against_the_text() {
    let range = |start, end| TextRange::checked(start, end, 10);
    assert!(range(2, 10) == Ok(TextRange { start: 2, end: 10 }));
    assert!(range(0, 0) == Ok(TextRange { start: 0, end: 0 }));
    for (start, end) in [
        (-1, 3),
        (3, -1),
        (4, 3),
        (0, 11),
        (11, 11),
        (i32::MIN, i32::MAX),
    ] {
        assert!(range(start, end) == Err(StoreError::BadPosition));
    }
}

#[test]
fn an_extent_is_checked_against_the_text() {
    let range = |start, count| TextRange::from_extent(start, count, 10);
    assert!(range(2, 8) == Ok(TextRange { start: 2, end: 10 }));
    for (start, count) in [(-1, 3), (3, -1), (2, 9), (i32::MAX, i32::MAX)] {
        assert!(range(start, count) == Err(StoreError::BadPosition));
    }
}

#[test]
fn each_refusal_has_its_result_code() {
    let code = |error: StoreError| error.result_code().cast_unsigned();
    assert_eq!(code(StoreError::NoLock), 0x8004_0201);
    assert_eq!(code(StoreError::ReadOnly), 0x8004_0209);
    assert_eq!(code(StoreError::BadPosition), 0x8004_0200);
    assert_eq!(code(StoreError::BadArgument), 0x8007_0057);
    assert_eq!(code(StoreError::NoLayout), 0x8004_0206);
}

#[test]
fn a_range_prints_no_offset() {
    let range = TextRange { start: 3, end: 7 };
    assert_eq!(format!("{range:?}"), "TextRange { .. }");
    let field = FieldState {
        len: 7,
        read_only: false,
    };
    assert_eq!(format!("{field:?}"), "FieldState { read_only: false, .. }");
}
