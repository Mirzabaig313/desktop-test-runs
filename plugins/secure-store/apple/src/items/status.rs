//! The keychain's answers, by name.

use framebind_plugin_secure_store::platform::ErrorCode;

/// An `OSStatus`. Each constant names the line of `Security.framework/Headers/SecBase.h` (macOS
/// 27.0 SDK; the iOS 27.0 SDK has the same file) that defines it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Status(pub(crate) i32);

impl Status {
    /// `errSecSuccess`, `SecBase.h:326`.
    pub(crate) const SUCCESS: Status = Status(0);
    /// `errSecDiskFull`, `SecBase.h:328`.
    pub(crate) const DISK_FULL: Status = Status(-34);
    /// `errSecIO`, `SecBase.h:330`.
    pub(crate) const IO: Status = Status(-36);
    /// `errSecInternalComponent`, `SecBase.h:338`. This crate gives it itself for an answer that is
    /// not of the type that was asked for.
    pub(crate) const INTERNAL_COMPONENT: Status = Status(-2070);
    /// `errSecMissingEntitlement`, `SecBase.h:341`: no provisioning profile gives the app a
    /// keychain. On a Mac a write alone says it.
    pub(crate) const MISSING_ENTITLEMENT: Status = Status(-34018);
    /// `errSecDuplicateItem`, `SecBase.h:352`.
    pub(crate) const DUPLICATE_ITEM: Status = Status(-25299);
    /// `errSecItemNotFound`, `SecBase.h:353`.
    pub(crate) const ITEM_NOT_FOUND: Status = Status(-25300);
    /// `errSecInteractionNotAllowed`, `SecBase.h:361`: the device is locked.
    pub(crate) const INTERACTION_NOT_ALLOWED: Status = Status(-25308);

    /// `Ok` for success alone.
    pub(crate) fn done(self) -> Result<(), ErrorCode> {
        if self == Status::SUCCESS {
            Ok(())
        } else {
            Err(self.error())
        }
    }

    /// What the app is told of a call that failed with this. "Not found" and "duplicate" are for
    /// the caller to read first, where they are answers; here they are as unexpected as any code
    /// that has no name.
    pub(crate) fn error(self) -> ErrorCode {
        match self {
            Status::MISSING_ENTITLEMENT => ErrorCode::NotSigned,
            Status::INTERACTION_NOT_ALLOWED => ErrorCode::Locked,
            Status::DISK_FULL | Status::IO => ErrorCode::Io,
            _ => ErrorCode::Unavailable,
        }
    }
}
