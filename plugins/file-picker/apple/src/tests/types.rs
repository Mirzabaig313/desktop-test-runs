//! The kind of each type a request can carry.

use crate::types::{TypeKind, kind_of};

#[test]
fn each_type_has_its_kind() {
    for (mime_type, kind) in [
        ("*/*", TypeKind::Any),
        ("image/*", TypeKind::Image),
        ("audio/*", TypeKind::Audio),
        ("video/*", TypeKind::Movie),
        ("text/*", TypeKind::Text),
        ("application/*", TypeKind::Unknown),
        ("imagery/*", TypeKind::Unknown),
        ("image/png", TypeKind::Exact("image/png")),
        ("application/pdf", TypeKind::Exact("application/pdf")),
    ] {
        assert_eq!(kind_of(mime_type), kind, "{mime_type}");
    }
}
