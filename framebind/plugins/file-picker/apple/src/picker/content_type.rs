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
    /// `UniformTypeIdentifiers/UTType.h:33`, a subclass of `NSObject`.
    #[unsafe(super(NSObject))]
    #[derive(Debug, PartialEq, Eq, Hash)]
    pub(super) struct UTType;
);

// SAFETY: the header marks the class `NS_SWIFT_SENDABLE` (`UTType.h:33`): a type never changes, so
// any thread may use and release it.
unsafe impl Send for UTType {}
// SAFETY: as for `Send`.
unsafe impl Sync for UTType {}

// `UTType *const` each, set before any code of the app runs.
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {
    /// `UniformTypeIdentifiers/UTCoreTypes.h:26`: the base of every file and folder. The Mac's
    /// panel takes no type for the same.
    #[cfg(target_os = "ios")]
    static UTTypeItem: &'static UTType;
    /// `UTCoreTypes.h:66`: every file's bytes.
    static UTTypeData: &'static UTType;
    /// `UTCoreTypes.h:160`.
    static UTTypeText: &'static UTType;
    /// `UTCoreTypes.h:566`.
    static UTTypeImage: &'static UTType;
    /// `UTCoreTypes.h:798`.
    static UTTypeMovie: &'static UTType;
    /// `UTCoreTypes.h:816`.
    static UTTypeAudio: &'static UTType;
    /// `UTTagClass.h:27`.
    static UTTagClassMIMEType: &'static NSString;
}

impl UTType {
    /// The type of every file.
    #[cfg(target_os = "ios")]
    pub(super) fn item() -> Retained<UTType> {
        // SAFETY: a constant of the framework's that never changes.
        unsafe { UTTypeItem }.retain()
    }

    /// Every type the system has for `mime_type`; none when it knows none. The system then makes
    /// a dynamic type (`UTType.h:335-338`), which no file has.
    fn of_mime_type(mime_type: &str) -> Vec<Retained<UTType>> {
        let mime_type = NSString::from_str(mime_type);
        // SAFETY: `UTType.h:340`: a tag, its class and a type or nil, for an array of types. The
        // two constants never change.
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
        // SAFETY: the getter of a `BOOL` property (`UTType.h:237`).
        unsafe { msg_send![self, isDynamic] }
    }

    /// The type's own MIME type, if it has one.
    pub(super) fn mime_type(&self) -> Option<Zeroizing<String>> {
        // SAFETY: the getter of a nullable string property (`UTType.h:199`).
        let mime_type: Option<Retained<NSString>> = unsafe { msg_send![self, preferredMIMEType] };
        mime_type.as_deref().and_then(text_of)
    }

    #[cfg(test)]
    pub(super) fn identifier(&self) -> String {
        // SAFETY: the getter of a string property (`UTType.h:170`).
        let identifier: Retained<NSString> = unsafe { msg_send![self, identifier] };
        identifier.to_string()
    }
}

/// The uniform types a picker offers for the request's `types`; none for every file: when the
/// request names no type or `*/*`, and when the system does not know one of them, since a picker
/// for the others would refuse a file the app asked for.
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

/// The uniform types of one kind; none for one that no known type covers, or that every file has.
fn uniform_types(kind: TypeKind<'_>) -> Vec<Retained<UTType>> {
    // SAFETY: constants of the framework's that never change.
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
