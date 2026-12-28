//! What each type of a request asks the picker for.

/// The uniform type that a type of the request stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypeKind<'a> {
    /// `*/*`: every file.
    Any,
    Image,
    Audio,
    Movie,
    Text,
    /// A type with no wildcard, for the system's table.
    Exact(&'a str),
    /// Another wildcard, which no one uniform type covers.
    Unknown,
}

/// `mime_type` is in the grammar of `PickOptions::with_types`: a `*` stands alone as a subtype, or
/// in `*/*`, and every letter is lower-case.
pub(crate) fn kind_of(mime_type: &str) -> TypeKind<'_> {
    let Some(family) = mime_type.strip_suffix("/*") else {
        return TypeKind::Exact(mime_type);
    };
    match family {
        "*" => TypeKind::Any,
        "image" => TypeKind::Image,
        "audio" => TypeKind::Audio,
        "video" => TypeKind::Movie,
        "text" => TypeKind::Text,
        _ => TypeKind::Unknown,
    }
}
