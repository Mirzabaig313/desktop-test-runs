//! A fake of an Apple device: its data protection keychain and the app's folder, which outlive a
//! process, and the processes of the app on it.
//!
//! The keychain reads the dictionaries as Apple's does, by the headers and the published source: it
//! refuses a search limit in a delete or an update, takes an item that it cannot decode for absent
//! and deletes it, and finds no item that is there while the device is locked. An app with no
//! access hears the reason from every call on an iPhone; on a Mac a search says "not found". The
//! folder has two states, what programs see and what is on the disk; a power cut leaves the second.
//! A name is on the disk once the folder that holds it was synced.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use framebind_plugin_secure_store::platform::testing::{Bench, FakeSystem, Planted};
use zeroize::Zeroizing;

use crate::SecureStoreHalf;
use crate::bundle::BundleFacts;
use crate::first_run::{FileAnswer, FirstRun, Folder, Progress};
use crate::items::{Changes, Key, Keychain, Query, Status, Value};
use crate::keeper::{KeychainKeeper, Machine};

pub(crate) const BUNDLE_ID: &str = "dev.framebind.test.app";
pub(crate) const SERVICE: &str = "dev.framebind.test.app.framebind.secure_store";
pub(crate) const TODAYS_CLASS: &str = "when unlocked, this device only";

/// One item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) service: String,
    pub(crate) account: String,
    pub(crate) class: String,
    pub(crate) secret: Vec<u8>,
    pub(crate) is_damaged: bool,
}

impl Item {
    pub(crate) fn of(service: &str, account: &str, secret: &[u8]) -> Item {
        Item {
            service: service.to_owned(),
            account: account.to_owned(),
            class: TODAYS_CLASS.to_owned(),
            secret: secret.to_vec(),
            is_damaged: false,
        }
    }
}

/// The names in the app's folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Files {
    pub(crate) folder: bool,
    pub(crate) pending: bool,
    pub(crate) marker: bool,
}

/// How a step goes other than well.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fault {
    File(ErrorKind),
    Keychain(Status),
}

/// The process died here.
struct Killed;

#[derive(Default)]
pub(crate) struct State {
    pub(crate) items: Vec<Item>,
    pub(crate) files: Files,
    /// What a power cut leaves.
    on_disk: Files,
    /// The pending file or the marker is itself on the disk, whatever its name.
    is_file_synced: bool,
    /// Each step, in order.
    pub(crate) steps: Vec<&'static str>,
    /// Each dictionary that the keychain was given, with what it was for.
    pub(crate) asked: Vec<(&'static str, BTreeMap<String, String>)>,
    /// What a step answers in place of its work.
    pub(crate) faults: BTreeMap<&'static str, Fault>,
    pub(crate) is_locked: bool,
    pub(crate) is_unsigned: bool,
    pub(crate) is_a_mac: bool,
    /// Another process adds this item just before the next add.
    pub(crate) added_meanwhile: Option<Item>,
    /// The process dies in place of the step with this number.
    pub(crate) killed_at: Option<usize>,
}

/// The device, with what outlives a process.
#[derive(Clone, Default)]
pub(crate) struct Device {
    bench: Bench,
    state: Arc<Mutex<State>>,
}

impl Device {
    pub(crate) fn new() -> Device {
        Device::default()
    }

    /// One whose app has run before.
    pub(crate) fn with_marker() -> Device {
        let device = Device::new();
        let files = Files {
            folder: true,
            pending: false,
            marker: true,
        };
        let mut state = device.state();
        (state.files, state.on_disk) = (files, files);
        state.is_file_synced = true;
        drop(state);
        device
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn holding(self, items: &[Item]) -> Device {
        self.state().items.extend_from_slice(items);
        self
    }

    /// Has `step` answer `fault` in place of its work.
    pub(crate) fn fails(&self, step: &'static str, fault: Fault) {
        self.state().faults.insert(step, fault);
    }

    pub(crate) fn works_again(&self) {
        self.state().faults.clear();
    }

    /// The steps since the last take.
    pub(crate) fn steps(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.state().steps)
    }

    /// The items under the app's service, by name.
    pub(crate) fn kept(&self) -> BTreeMap<String, Vec<u8>> {
        let state = self.state();
        let of_the_app = state.items.iter().filter(|item| item.service == SERVICE);
        of_the_app
            .map(|item| (item.account.clone(), item.secret.clone()))
            .collect()
    }

    /// The app was deleted: its folder goes, and its items stay.
    pub(crate) fn uninstall(&self) {
        let mut state = self.state();
        state.files = Files::default();
        state.on_disk = Files::default();
    }

    /// The power went: names that were not put on the disk are as they were there.
    pub(crate) fn cut_the_power(&self) {
        let mut state = self.state();
        if !state.on_disk.folder {
            state.on_disk = Files::default();
        }
        state.files = state.on_disk;
    }

    /// Runs `work`, which may be killed on the way: `None` then.
    pub(crate) fn until_killed<T>(&self, step: usize, work: impl FnOnce() -> T) -> Option<T> {
        self.state().steps.clear();
        self.state().killed_at = Some(step);
        let ended = panic::catch_unwind(AssertUnwindSafe(work));
        self.state().killed_at = None;
        match ended {
            Ok(value) => Some(value),
            Err(killed) if killed.is::<Killed>() => None,
            Err(failed) => panic::resume_unwind(failed),
        }
    }

    /// A step of the system's begins. No lock is held while the bench holds it.
    fn begin(&self, step: &'static str) -> Result<MutexGuard<'_, State>, Fault> {
        self.bench.step();
        let mut state = self.state();
        if state.killed_at == Some(state.steps.len()) {
            drop(state);
            // No panic message: nothing went wrong.
            panic::resume_unwind(Box::new(Killed));
        }
        state.steps.push(step);
        match state.faults.get(step) {
            Some(&fault) => Err(fault),
            None => Ok(state),
        }
    }

    fn file_step(
        &self,
        step: &'static str,
        work: impl FnOnce(&mut State) -> FileAnswer,
    ) -> FileAnswer {
        match self.begin(step) {
            Ok(mut state) => work(&mut state),
            Err(Fault::File(kind)) => Err(kind),
            Err(Fault::Keychain(_)) => panic!("{step} is a step of the folder"),
        }
    }

    fn keychain_step<T>(
        &self,
        step: &'static str,
        pairs: &[(Key, Value<'_>)],
        work: impl FnOnce(&mut State, &Asked) -> Result<T, Status>,
    ) -> Result<T, Status> {
        let mut state = match self.begin(step) {
            Ok(state) => state,
            Err(Fault::Keychain(status)) => return Err(status),
            Err(Fault::File(_)) => panic!("{step} is a step of the keychain"),
        };
        state.asked.push((step, in_words(pairs)));
        if state.is_unsigned {
            let is_a_search = ["find", "read", "count"].contains(&step);
            return Err(if is_a_search && state.is_a_mac {
                Status::ITEM_NOT_FOUND
            } else {
                Status::MISSING_ENTITLEMENT
            });
        }
        work(&mut state, &Asked::read(pairs)?)
    }
}

/// `errSecParam`, `SecBase.h:332`.
pub(crate) const PARAM: Status = Status(-50);

/// A dictionary with each pair in words, a secret by its length.
pub(crate) fn in_words(pairs: &[(Key, Value<'_>)]) -> BTreeMap<String, String> {
    let words = pairs.iter().map(|(key, value)| {
        let value = match value {
            Value::GenericPassword => "generic password".to_owned(),
            Value::Text(text) => (*text).to_owned(),
            Value::Flag(flag) => flag.to_string(),
            Value::WhenUnlockedThisDeviceOnly => TODAYS_CLASS.to_owned(),
            Value::LimitOne => "one".to_owned(),
            Value::LimitAll => "all".to_owned(),
            Value::Secret(secret) => format!("{} bytes", secret.expose().len()),
        };
        (format!("{key:?}"), value)
    });
    let words: BTreeMap<String, String> = words.collect();
    assert_eq!(words.len(), pairs.len(), "a key is given twice");
    words
}

fn secret_in(pairs: &[(Key, Value<'_>)]) -> Option<Vec<u8>> {
    pairs.iter().find_map(|(_, value)| match value {
        Value::Secret(secret) => Some(secret.expose().to_vec()),
        _ => None,
    })
}

/// A dictionary, as the keychain reads it.
struct Asked {
    service: Option<String>,
    account: Option<String>,
    class: Option<String>,
    secret: Option<Vec<u8>>,
    has_limit: bool,
}

impl Asked {
    /// Refuses what is no search in the data protection keychain, for this device alone.
    fn read(pairs: &[(Key, Value<'_>)]) -> Result<Asked, Status> {
        let words = in_words(pairs);
        let has = |key: &str, value: &str| words.get(key).is_some_and(|word| word == value);
        if !has("Class", "generic password")
            || !has("UseDataProtectionKeychain", "true")
            || !has("Synchronizable", "false")
        {
            return Err(PARAM);
        }
        Ok(Asked {
            service: words.get("Service").cloned(),
            account: words.get("Account").cloned(),
            class: words.get("Accessible").cloned(),
            secret: secret_in(pairs),
            has_limit: words.contains_key("MatchLimit"),
        })
    }

    /// A part that is not named matches everything, as in the real one.
    fn matches(&self, item: &Item) -> bool {
        let is = |asked: &Option<String>, of: &str| asked.as_ref().is_none_or(|asked| asked == of);
        is(&self.service, &item.service) && is(&self.account, &item.account)
    }
}

impl State {
    /// How many items match. What cannot be decoded "was never here", and goes. While the
    /// device is locked none that is there can be decoded.
    fn matches(&mut self, asked: &Asked) -> Result<usize, Status> {
        self.items
            .retain(|item| !(item.is_damaged && asked.matches(item)));
        match self.items.iter().filter(|item| asked.matches(item)).count() {
            0 => Err(Status::ITEM_NOT_FOUND),
            _ if self.is_locked => Err(Status::INTERACTION_NOT_ALLOWED),
            count => Ok(count),
        }
    }

    fn check_unlocked(&self) -> Result<(), Status> {
        if self.is_locked {
            return Err(Status::INTERACTION_NOT_ALLOWED);
        }
        Ok(())
    }
}

fn status(answer: Result<(), Status>) -> Status {
    answer.err().unwrap_or(Status::SUCCESS)
}

impl Keychain for Device {
    fn find(&self, query: &Query<'_>) -> Status {
        let found = self.keychain_step("find", query.pairs(), State::matches);
        status(found.map(drop))
    }

    fn read(&self, query: &Query<'_>) -> Result<Zeroizing<Vec<u8>>, Status> {
        self.keychain_step("read", query.pairs(), |state, asked| {
            state.matches(asked)?;
            let item = state.items.iter().find(|item| asked.matches(item));
            let item = item.ok_or(Status::ITEM_NOT_FOUND)?;
            Ok(Zeroizing::new(item.secret.clone()))
        })
    }

    fn count(&self, query: &Query<'_>) -> Result<usize, Status> {
        self.keychain_step("count", query.pairs(), State::matches)
    }

    fn add(&self, item: &Query<'_>) -> Status {
        status(self.keychain_step("add", item.pairs(), |state, asked| {
            state.check_unlocked()?;
            let meanwhile = state.added_meanwhile.take();
            state.items.extend(meanwhile);
            if state.items.iter().any(|item| asked.matches(item)) {
                return Err(Status::DUPLICATE_ITEM);
            }
            state.items.push(Item {
                service: asked.service.clone().ok_or(PARAM)?,
                account: asked.account.clone().ok_or(PARAM)?,
                class: asked.class.clone().ok_or(PARAM)?,
                secret: asked.secret.clone().ok_or(PARAM)?,
                is_damaged: false,
            });
            Ok(())
        }))
    }

    fn update(&self, query: &Query<'_>, changes: &Changes<'_>) -> Status {
        status(self.keychain_step("update", query.pairs(), |state, asked| {
            let new = in_words(changes.pairs());
            let secret = secret_in(changes.pairs());
            state.asked.push(("changes", new.clone()));
            if asked.has_limit {
                return Err(PARAM);
            }
            state.matches(asked)?;
            for item in state.items.iter_mut().filter(|item| asked.matches(item)) {
                if let Some(class) = new.get("Accessible") {
                    item.class.clone_from(class);
                }
                if let Some(secret) = &secret {
                    item.secret.clone_from(secret);
                }
            }
            Ok(())
        }))
    }

    /// On a locked device too: a delete opens nothing.
    fn delete(&self, query: &Query<'_>) -> Status {
        status(self.keychain_step("delete", query.pairs(), |state, asked| {
            if asked.has_limit {
                return Err(PARAM);
            }
            let before = state.items.len();
            state.items.retain(|item| !asked.matches(item));
            if state.items.len() == before {
                return Err(Status::ITEM_NOT_FOUND);
            }
            Ok(())
        }))
    }
}

/// Makes a name that must not be there, in a folder that has to be.
fn make(name: &mut bool, parent: bool) -> FileAnswer {
    if !parent {
        return Err(ErrorKind::NotFound);
    }
    if *name {
        return Err(ErrorKind::AlreadyExists);
    }
    *name = true;
    Ok(())
}

impl Folder for Device {
    fn open_marker(&self) -> FileAnswer {
        self.file_step("open marker", |state| {
            state.files.marker.then_some(()).ok_or(ErrorKind::NotFound)
        })
    }

    fn make_folder(&self) -> FileAnswer {
        self.file_step("make folder", |state| make(&mut state.files.folder, true))
    }

    fn make_pending(&self) -> FileAnswer {
        self.file_step("make pending", |state| {
            state.is_file_synced = false;
            match make(&mut state.files.pending, state.files.folder) {
                Err(ErrorKind::AlreadyExists) => Ok(()),
                made => made,
            }
        })
    }

    fn rename_pending_to_marker(&self) -> FileAnswer {
        self.file_step("rename", |state| {
            if !state.files.pending {
                return Err(ErrorKind::NotFound);
            }
            state.files.pending = false;
            state.files.marker = true;
            Ok(())
        })
    }

    fn sync_marker(&self) -> FileAnswer {
        self.file_step("sync marker", |state| {
            state.is_file_synced = state.files.marker;
            state.files.marker.then_some(()).ok_or(ErrorKind::NotFound)
        })
    }

    fn sync_folder(&self) -> FileAnswer {
        self.file_step("sync folder", |state| {
            state.on_disk.pending = state.files.pending;
            state.on_disk.marker = state.files.marker && state.is_file_synced;
            Ok(())
        })
    }

    fn sync_parent(&self) -> FileAnswer {
        self.file_step("sync parent", |state| {
            state.on_disk.folder = state.files.folder;
            Ok(())
        })
    }
}

/// The app's bundle.
pub(crate) fn app_bundle() -> BundleFacts {
    BundleFacts {
        identifier: Some(BUNDLE_ID.to_owned()),
        path: "/private/var/containers/Bundle/Application/X/App.app".to_owned(),
        declares_an_extension: false,
    }
}

/// One process of the app: its halves share the progress of the first-run rule.
pub(crate) struct Process {
    device: Device,
    machine: Machine,
    /// `None` for the app's Mac build.
    progress: Option<&'static Mutex<Progress>>,
    is_an_iphone_app_on_a_mac: bool,
    has_access: &'static AtomicBool,
}

impl Process {
    pub(crate) fn on_an_iphone(device: &Device) -> Process {
        Process {
            device: device.clone(),
            machine: Machine::Device,
            // As long as the program, like the `static` it stands for.
            progress: Some(Box::leak(Box::default())),
            is_an_iphone_app_on_a_mac: false,
            has_access: Box::leak(Box::default()),
        }
    }

    pub(crate) fn of_an_iphone_app_on_a_mac(device: &Device) -> Process {
        device.state().is_a_mac = true;
        Process {
            is_an_iphone_app_on_a_mac: true,
            ..Process::on_an_iphone(device)
        }
    }

    pub(crate) fn on_a_mac(device: &Device) -> Process {
        device.state().is_a_mac = true;
        Process {
            progress: None,
            ..Process::on_an_iphone(device)
        }
    }

    pub(crate) fn in_the_simulator(device: &Device) -> Process {
        Process {
            machine: Machine::Simulator,
            ..Process::on_an_iphone(device)
        }
    }

    pub(crate) fn keeper(&self) -> KeychainKeeper {
        self.keeper_in(app_bundle)
    }

    pub(crate) fn keeper_in(
        &self,
        bundle: impl Fn() -> BundleFacts + Send + Sync + 'static,
    ) -> KeychainKeeper {
        KeychainKeeper {
            keychain: Arc::new(self.device.clone()),
            machine: self.machine,
            read_bundle: Box::new(bundle),
            service: OnceLock::new(),
            has_access: self.has_access,
            first_run: self.progress.and_then(|progress| {
                let folder = Arc::new(self.device.clone());
                FirstRun::unless_on_a_mac(self.is_an_iphone_app_on_a_mac, folder, progress)
            }),
        }
    }
}

/// The shared checks' view of a process on a new device. `IS_A_MAC` and `IS_THE_SIMULATOR` say on
/// which.
pub(crate) struct System<const IS_A_MAC: bool, const IS_THE_SIMULATOR: bool> {
    device: Device,
    process: Process,
}

pub(crate) type Iphone = System<false, false>;
pub(crate) type Mac = System<true, false>;
pub(crate) type Simulator = System<false, true>;

impl<const IS_A_MAC: bool, const IS_THE_SIMULATOR: bool> FakeSystem
    for System<IS_A_MAC, IS_THE_SIMULATOR>
{
    type Half = SecureStoreHalf;

    /// Its app has run before: the first-run rule would erase what the checks plant.
    fn new() -> Self {
        let device = Device::with_marker();
        let process = match (IS_A_MAC, IS_THE_SIMULATOR) {
            (true, _) => Process::on_a_mac(&device),
            (_, true) => Process::in_the_simulator(&device),
            _ => Process::on_an_iphone(&device),
        };
        System { device, process }
    }

    fn bench(&self) -> &Bench {
        &self.device.bench
    }

    fn half(&self) -> SecureStoreHalf {
        SecureStoreHalf::with_engine(Some(self.device.bench.engine(self.process.keeper())))
    }

    /// The keychain says "none" of a damaged item, and knows no lost key and no version.
    fn plant(&self, name: &str, secret: &[u8], planted: Planted) -> bool {
        let is_here = match planted {
            Planted::InHardware => !IS_THE_SIMULATOR,
            Planted::InSoftware => IS_THE_SIMULATOR,
            _ => false,
        };
        if is_here {
            let item = Item::of(SERVICE, name, secret);
            self.device.state().items.push(item);
        }
        is_here
    }

    fn holds(&self, name: &str) -> bool {
        self.device.kept().contains_key(name)
    }
}
