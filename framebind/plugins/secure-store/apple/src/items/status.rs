use framebind_plugin_secure_store::platform::ErrorCode;

/// An `OSStatus` of `Security.framework/Headers/SecBase.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Status(pub(crate) i32);

impl Status {
    /// `errSecSuccess`.
    pub(crate) const SUCCESS: Status = Status(0);
    /// `errSecDiskFull`.
    pub(crate) const DISK_FULL: Status = Status(-34);
    /// `errSecIO`.
    pub(crate) const IO: Status = Status(-36);
    /// `errSecInternalComponent`. This crate also uses it for an answer of the wrong type.
    pub(crate) const INTERNAL_COMPONENT: Status = Status(-2070);
    /// `errSecMissingEntitlement`: no provisioning profile gives the app a keychain. On a Mac only
    /// a write says it.
    pub(crate) const MISSING_ENTITLEMENT: Status = Status(-34018);
    /// `errSecDuplicateItem`.
    pub(crate) const DUPLICATE_ITEM: Status = Status(-25299);
    /// `errSecItemNotFound`.
    pub(crate) const ITEM_NOT_FOUND: Status = Status(-25300);
    /// `errSecInteractionNotAllowed`: the device is locked.
    pub(crate) const INTERACTION_NOT_ALLOWED: Status = Status(-25308);

    pub(crate) fn done(self) -> Result<(), ErrorCode> {
        if self == Status::SUCCESS {
            Ok(())
        } else {
            Err(self.error())
        }
    }

    /// "Not found" and "duplicate" are answers that the caller reads first. Here they are as
    /// unexpected as any code without a name.
    pub(crate) fn error(self) -> ErrorCode {
        match self {
            Status::MISSING_ENTITLEMENT => ErrorCode::NotSigned,
            Status::INTERACTION_NOT_ALLOWED => ErrorCode::Locked,
            Status::DISK_FULL | Status::IO => ErrorCode::Io,
            _ => ErrorCode::Unavailable,
        }
    }
}
