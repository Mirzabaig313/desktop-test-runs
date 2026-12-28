//! The uniform types of UniformTypeIdentifiers, declared by hand: the ones a picker offers for a
//! request, and the MIME type of a picked file.

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{ClassType, Message, extern_class, msg_send};
use objc2_foundation::{NSArray, NSString};
use zeroize::Zeroizing;

use super::text_of;
use crate::types::{TypeKind, kind_of};

extern_class!(
    /// From `UniformTypeIdentifiers/UTType.h`.
    #[unsafe(super(NSObject))]
    #[derive(Debug, PartialEq, Eq, Hash)]
    pub(super) struct UTType;
);

// SAFETY: the header marks the class `NS_SWIFT_SENDABLE` (`UTType.h`). A type is immutable, so any
// thread may use and release it.
unsafe impl Send for UTType {}
// SAFETY: as for `Send`.
unsafe impl Sync for UTType {}

// Each is a `UTType *const`, set before any code of the app runs (`UTCoreTypes.h`).
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {
    /// The base of every file and folder. The Mac's panel takes no type for the same.
    #[cfg(target_os = "ios")]
    static UTTypeItem: &'static UTType;
    /// The base of every type with bytes.
    static UTTypeData: &'static UTType;
    static UTTypeText: &'static UTType;
    static UTTypeImage: &'static UTType;
    static UTTypeMovie: &'static UTType;
    static UTTypeAudio: &'static UTType;
    static UTTagClassMIMEType: &'static NSString;
}

impl UTType {
    #[cfg(target_os = "ios")]
    pub(super) fn item() -> Retained<UTType> {
        // SAFETY: a constant of the framework that never changes.
        unsafe { UTTypeItem }.retain()
    }

    /// Every type the system has for `mime_type`. When it knows none it makes a dynamic type, which
    /// no file has, so those are left out.
    fn of_mime_type(mime_type: &str) -> Vec<Retained<UTType>> {
        let mime_type = NSString::from_str(mime_type);
        // SAFETY: the method takes a tag, its class and a type or nil, and returns an array of
        // types (`UTType.h`). The two constants never change.
        let known: Retained<NSArray<UTType>> = unsafe {
            msg_send![
                UTType::class(),
                typesWithTag: &*mime_type,
                tagClass: UTTagClassMIMEType,
                conformingToType: UTTypeData,
            ]
        };
        known.iter().filter(|known| !known.is_dynamic()).collect()
    }

    fn is_dynamic(&self) -> bool {
        // SAFETY: the getter of a `BOOL` property.
        unsafe { msg_send![self, isDynamic] }
    }

    pub(super) fn mime_type(&self) -> Option<Zeroizing<String>> {
        // SAFETY: the getter of a nullable string property.
        let mime_type: Option<Retained<NSString>> = unsafe { msg_send![self, preferredMIMEType] };
        mime_type.as_deref().and_then(text_of)
    }

    #[cfg(test)]
    pub(super) fn identifier(&self) -> String {
        // SAFETY: the getter of a string property.
        let identifier: Retained<NSString> = unsafe { msg_send![self, identifier] };
        identifier.to_string()
    }
}

/// The uniform types a picker offers for the request's `types`, none for every file. That is the
/// case when the request names no type or `*/*`, and when the system does not know one of them: a
/// picker for the others would refuse a file the app asked for.
pub(super) fn offered(types: &[String]) -> Vec<Retained<UTType>> {
    let mut offered = Vec::new();
    for mime_type in types {
        let known = uniform_types(kind_of(mime_type));
        if known.is_empty() {
            return Vec::new();
        }
        offered.extend(known);
    }
    offered
}

/// Empty for a kind that no known type covers, or that every file has.
fn uniform_types(kind: TypeKind<'_>) -> Vec<Retained<UTType>> {
    // SAFETY: constants of the framework that never change.
    let known = unsafe {
        match kind {
            TypeKind::Image => UTTypeImage,
            TypeKind::Audio => UTTypeAudio,
            TypeKind::Movie => UTTypeMovie,
            TypeKind::Text => UTTypeText,
            TypeKind::Exact(mime_type) => return UTType::of_mime_type(mime_type),
            TypeKind::Any | TypeKind::Unknown => return Vec::new(),
        }
    };
    vec![known.retain()]
}
