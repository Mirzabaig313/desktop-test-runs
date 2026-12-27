//! The dictionaries that the keychain is given, as plain values, each made in this file alone.
//!
//! Every search names the class, the app's service, the data protection keychain and "not in iCloud
//! Keychain". None names an access group: a new item goes to the app's default group, and a search
//! reads every group of the app's, where the service, which holds the bundle id, keeps two apps of
//! one developer apart. None names an accessibility class but the two that write one, so an item
//! that was made with another class is found, replaced and deleted.

use std::fmt;

use framebind_plugin_secure_store::Secret;

/// The service of one app's items, and beside it that of the first-run rule's note, which is no
/// item of the app's: nothing counts it, and no `clear` deletes it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Service {
    items: String,
    #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
    note: String,
}

impl Service {
    /// `None` for an app with no id: its items could be another app's.
    pub(crate) fn of_app(bundle_id: &str) -> Option<Service> {
        if bundle_id.is_empty() {
            return None;
        }
        Some(Service {
            items: format!("{bundle_id}.framebind.secure_store"),
            #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
            note: format!("{bundle_id}.framebind.secure_store.keep"),
        })
    }
}

/// A key of a dictionary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Class,
    Service,
    /// The secret's name.
    Account,
    UseDataProtectionKeychain,
    Synchronizable,
    Accessible,
    ValueData,
    MatchLimit,
    ReturnData,
    ReturnPersistentRef,
}

/// The value of a key.
#[derive(Clone, Copy)]
pub(crate) enum Value<'a> {
    GenericPassword,
    Text(&'a str),
    Flag(bool),
    WhenUnlockedThisDeviceOnly,
    LimitOne,
    LimitAll,
    Secret(&'a Secret),
}

/// A search, or a new item with all it is made of.
pub(crate) struct Query<'a>(Vec<(Key, Value<'a>)>);

impl<'a> Query<'a> {
    /// Every item of the app: for a delete. The keychain takes a limit from `SecItemCopyMatching`
    /// alone and refuses it from the other functions on an iPhone; a delete takes every match by
    /// itself (`Security.framework/Headers/SecItem.h:1261`).
    pub(crate) fn every(service: &'a Service) -> Query<'a> {
        Query::all_of(&service.items)
    }

    fn all_of(service: &'a str) -> Query<'a> {
        Query(vec![
            (Key::Class, Value::GenericPassword),
            (Key::Service, Value::Text(service)),
            (Key::UseDataProtectionKeychain, Value::Flag(true)),
            (Key::Synchronizable, Value::Flag(false)),
        ])
    }

    /// The item under `name`.
    pub(crate) fn one(service: &'a Service, name: &'a str) -> Query<'a> {
        Query::every(service).with(Key::Account, Value::Text(name))
    }

    /// The first-run rule's note.
    #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
    pub(crate) fn note(service: &'a Service) -> Query<'a> {
        Query::all_of(&service.note).with(Key::Account, Value::Text("keep"))
    }

    /// The note to add. `content` is no secret.
    #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
    pub(crate) fn new_note(service: &'a Service, content: &'a Secret) -> Query<'a> {
        Query::note(service).with_changes(Changes::to(content))
    }

    /// The bytes of the item under `name`.
    pub(crate) fn data(service: &'a Service, name: &'a str) -> Query<'a> {
        Query::one(service, name)
            .with(Key::MatchLimit, Value::LimitOne)
            .with(Key::ReturnData, Value::Flag(true))
    }

    /// A reference to each item of the app, which holds no name and no secret.
    pub(crate) fn references(service: &'a Service) -> Query<'a> {
        Query::every(service)
            .with(Key::MatchLimit, Value::LimitAll)
            .with(Key::ReturnPersistentRef, Value::Flag(true))
    }

    /// The item to add under `name`.
    pub(crate) fn new_item(service: &'a Service, name: &'a str, secret: &'a Secret) -> Query<'a> {
        Query::one(service, name).with_changes(Changes::to(secret))
    }

    fn with_changes(mut self, changes: Changes<'a>) -> Query<'a> {
        self.0.extend(changes.0);
        self
    }

    fn with(mut self, key: Key, value: Value<'a>) -> Query<'a> {
        self.0.push((key, value));
        self
    }

    pub(crate) fn pairs(&self) -> &[(Key, Value<'a>)] {
        &self.0
    }
}

/// What an update writes into an item.
pub(crate) struct Changes<'a>(Vec<(Key, Value<'a>)>);

impl<'a> Changes<'a> {
    /// What a put writes. The class goes with the secret each time, so an item that was made with
    /// another one gets today's.
    pub(crate) fn to(secret: &'a Secret) -> Changes<'a> {
        let mut changes = Changes::none();
        changes.0.push((Key::ValueData, Value::Secret(secret)));
        changes
    }

    /// The class alone, which every item has: an update has to name something.
    pub(crate) fn none() -> Changes<'a> {
        Changes(vec![(Key::Accessible, Value::WhenUnlockedThisDeviceOnly)])
    }

    pub(crate) fn pairs(&self) -> &[(Key, Value<'a>)] {
        &self.0
    }
}

/// The keys alone.
impl fmt::Debug for Query<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(key, _)| key))
            .finish()
    }
}
