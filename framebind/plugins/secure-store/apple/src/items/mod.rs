//! The app's items: what is asked of the keychain for each call, and what its answers mean. All of
//! it is plain values over the trait [`Keychain`], so it is tested on every host.

mod query;
mod status;

use std::sync::atomic::{AtomicBool, Ordering};

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{ErrorCode, Kept};
use zeroize::Zeroizing;

pub(crate) use query::{Changes, Query, Service};
#[cfg(any(target_vendor = "apple", test))]
pub(crate) use query::{Key, Value};
pub(crate) use status::Status;

/// No secret has this name: a name has no space.
const NO_NAME: &str = "no name";

/// The keychain's four functions, with what each call asks of the first one named apart.
pub(crate) trait Keychain: Send + Sync + 'static {
    /// `SecItemCopyMatching` that returns nothing but whether an item matches. It opens none.
    fn find(&self, query: &Query<'_>) -> Status;

    /// `SecItemCopyMatching` of one item's data.
    fn read(&self, query: &Query<'_>) -> Result<Zeroizing<Vec<u8>>, Status>;

    /// `SecItemCopyMatching` of every match; how many there are.
    fn count(&self, query: &Query<'_>) -> Result<usize, Status>;

    /// `SecItemAdd`.
    fn add(&self, item: &Query<'_>) -> Status;

    /// `SecItemUpdate`.
    fn update(&self, query: &Query<'_>, changes: &Changes<'_>) -> Status;

    /// `SecItemDelete`: every match.
    fn delete(&self, query: &Query<'_>) -> Status;
}

/// The items of one app. Every query names its service.
///
/// **"Not found" is believed only of an app that has access.** On a Mac an app with no provisioning
/// profile is told "not found" by a search, and [`Status::MISSING_ENTITLEMENT`] by a write alone.
/// An app reads "none" as a lost secret, so a search that finds nothing asks for the access too,
/// until the keychain has said once in this process that the app has it: a signature does not
/// change while the app runs.
#[derive(Clone, Copy)]
pub(crate) struct Items<'a> {
    keychain: &'a dyn Keychain,
    service: &'a Service,
    has_access: &'a AtomicBool,
}

impl<'a> Items<'a> {
    /// `has_access` is the process's: whether the keychain has said that the app has access.
    pub(crate) fn new(
        keychain: &'a dyn Keychain,
        service: &'a Service,
        has_access: &'a AtomicBool,
    ) -> Items<'a> {
        Items {
            keychain,
            service,
            has_access,
        }
    }

    /// Asks whether the app has access to the keychain: an update of an item that never is.
    pub(crate) fn check_access(&self) -> Result<(), ErrorCode> {
        let never = Query::one(self.service, NO_NAME);
        match self.keychain.update(&never, &Changes::none()) {
            Status::ITEM_NOT_FOUND => {}
            status => status.done()?,
        }
        self.has_access.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// `none`, for an app that has access.
    fn believe<T>(&self, none: T) -> Result<T, ErrorCode> {
        if !self.has_access.load(Ordering::Relaxed) {
            self.check_access()?;
        }
        Ok(none)
    }

    pub(crate) fn look(&self, name: &str) -> Result<Kept, ErrorCode> {
        match self.keychain.find(&Query::one(self.service, name)) {
            Status::ITEM_NOT_FOUND => self.believe(Kept::Nothing),
            status => status.done().map(|()| Kept::Secret),
        }
    }

    pub(crate) fn count(&self) -> Result<usize, ErrorCode> {
        match self.keychain.count(&Query::references(self.service)) {
            Err(Status::ITEM_NOT_FOUND) => self.believe(0),
            counted => counted.map_err(Status::error),
        }
    }

    pub(crate) fn get(&self, name: &str) -> Result<Option<Secret>, ErrorCode> {
        match self.keychain.read(&Query::data(self.service, name)) {
            Ok(bytes) => Ok(Some(Secret::new(bytes))),
            Err(Status::ITEM_NOT_FOUND) => self.believe(None),
            Err(status) => Err(status.error()),
        }
    }

    /// Replaces the item, or adds it when there is none. Each is one step of the keychain's, so a
    /// process that dies leaves the old secret or the new one.
    pub(crate) fn put(&self, name: &str, secret: &Secret) -> Result<(), ErrorCode> {
        let (one, changes) = (Query::one(self.service, name), Changes::to(secret));
        match self.keychain.update(&one, &changes) {
            Status::ITEM_NOT_FOUND => {}
            status => return status.done(),
        }
        match self
            .keychain
            .add(&Query::new_item(self.service, name, secret))
        {
            // Another process of the app added it since the update looked.
            Status::DUPLICATE_ITEM => self.keychain.update(&one, &changes).done(),
            status => status.done(),
        }
    }

    pub(crate) fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        match self.keychain.delete(&Query::one(self.service, name)) {
            Status::ITEM_NOT_FOUND => Ok(false),
            status => status.done().map(|()| true),
        }
    }

    pub(crate) fn clear(&self) -> Result<(), ErrorCode> {
        match self.delete_every_item() {
            Status::ITEM_NOT_FOUND => Ok(()),
            status => status.done(),
        }
    }

    /// Deletes every item of the app's service, and says what the keychain answered.
    pub(crate) fn delete_every_item(&self) -> Status {
        self.keychain.delete(&Query::every(self.service))
    }

    /// Whether the first-run rule's note is there.
    #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
    pub(crate) fn find_note(&self) -> Status {
        self.keychain.find(&Query::note(self.service))
    }

    /// Leaves the first-run rule's note. One that is there is as good.
    #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
    pub(crate) fn leave_note(&self) -> Result<(), ErrorCode> {
        let content = Secret::new(b"keep".to_vec().into());
        match self.keychain.add(&Query::new_note(self.service, &content)) {
            Status::DUPLICATE_ITEM => Ok(()),
            status => status.done(),
        }
    }
}

#[cfg(test)]
mod tests;
