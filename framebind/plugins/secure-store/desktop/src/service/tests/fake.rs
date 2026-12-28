//! A keyring that the test serves on a private bus, as `org.freedesktop.secrets`. It behaves as
//! GNOME Keyring, KWallet and KeePassXC do, each with what sets it apart, read in their sources.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};

use framebind_plugin_secure_store::platform::testing::Bench;
use framebind_portal::Connection;
use zbus::message::{Header, Message};
use zbus::{Address, DynamicType, ObjectPath, OwnedVariant, Variant};

use super::fixture::{LONG, PortalService, bounded, lock};
use crate::service::items::SERVICE_PATH;
use crate::service::link::SERVICE_NAME;

const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const SESSION_COLLECTION: &str = "/org/freedesktop/secrets/collection/session";
const NO_SUCH_OBJECT: &str = "org.freedesktop.Secret.Error.NoSuchObject";
const IS_LOCKED: &str = "org.freedesktop.Secret.Error.IsLocked";
const INVALID_ARGUMENTS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
const NO_SESSION: &str = "org.freedesktop.Secret.Error.NoSession";
const NOT_SUPPORTED: &str = "org.freedesktop.DBus.Error.NotSupported";

/// What a prompt does once it runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Prompting {
    /// It ends at once, as when the user says yes or nothing is asked.
    Accepted,
    /// The user closes the window.
    Dismissed,
    /// The user does nothing.
    Waiting,
    /// The user does nothing, and says yes just as the window is told to close.
    AcceptedAtTheDismissal,
    /// The service leaves the bus.
    Leaving,
    /// The item is made and its secret is refused, as KeePassXC does it: an entry with no secret is
    /// left, and the window ends as if the user had closed it.
    LeavingAnEmptyItem,
}

/// What a method answers in place of what it has to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wrong {
    /// Another type.
    Type,
    /// Nothing, until [`FakeKeyring::answer_late`].
    Silence,
    /// The error of this name.
    Error(&'static str),
    /// A path that a search gives so many times, each with a number of its own.
    Matches(usize),
    /// The path of an item that is so many bytes long.
    LongPath(usize),
    /// Each item that a search finds, twice.
    Twice,
    /// The secret as sent by another session, with parameters, or behind a header.
    OtherSession,
    Parameters,
}

#[derive(Clone)]
pub(super) struct Item {
    pub(super) path: String,
    pub(super) attributes: BTreeMap<String, String>,
    pub(super) label: String,
    pub(super) secret: Vec<u8>,
    pub(super) content_type: String,
    pub(super) modified: u64,
}

#[derive(Clone)]
pub(super) struct Collection {
    pub(super) path: String,
    pub(super) is_locked: bool,
    pub(super) items: Vec<Item>,
}

/// What a prompt does when it is accepted.
#[derive(Clone)]
enum Pending {
    Unlock(Vec<String>),
    MakeCollection,
    MakeItem {
        collection: String,
        item: Item,
        replaces: bool,
    },
    Delete(String),
}

/// Something that happens behind the next call of a method.
type Meanwhile = Box<dyn FnOnce(&mut Ring) + Send>;

/// The keyring.
pub(super) struct Ring {
    pub(super) collections: Vec<Collection>,
    /// The path of the collection that new items go to.
    pub(super) default: Option<String>,
    pub(super) prompting: Prompting,
    /// Whether it takes the plain transfer. KWallet 5.97 to 5.99 does not.
    pub(super) takes_plain: bool,
    /// Whether a search gives the items of a locked collection. KeePassXC's does not.
    pub(super) finds_locked: bool,
    /// Whether every new and every deleted item has a prompt. KeePassXC's have.
    pub(super) prompts_always: bool,
    /// Whether it asks the user before a connection may read an item. KeePassXC can.
    pub(super) grants_each: bool,
    /// Whether the collection `session` is there, open and with nothing in it, beside the others.
    /// GNOME Keyring always has it, in memory. It is not in `collections`.
    pub(super) has_session_collection: bool,
    /// Whether it writes over an item with the same attributes when it is told to.
    pub(super) replaces: bool,
    /// Whether it reads and writes as KWallet does: an item of a wallet that closed has no bytes,
    /// and what comes with a type of text becomes a string.
    pub(super) is_kwallet: bool,
    /// The time of the next change; it stands still unless the test moves it.
    pub(super) clock: u64,
    pub(super) wrong: HashMap<&'static str, Wrong>,
    beforehand: Vec<(&'static str, Meanwhile)>,
    meanwhile: Vec<(&'static str, Meanwhile)>,
    /// The windows that a deletion opened and that its dismissal did not close.
    windows: Vec<String>,
    grants: HashSet<(String, String)>,
    prompts: HashMap<String, Pending>,
    sessions: Vec<(String, String)>,
    /// The method and the caller of each call.
    pub(super) calls: Vec<(String, String)>,
    /// The paths of the prompts that ran.
    pub(super) shown: Vec<String>,
    pub(super) dismissed: usize,
    late: Vec<Message>,
    last_number: u32,
}

impl Ring {
    /// GNOME Keyring: one open collection, which is the default one.
    pub(super) fn gnome() -> Ring {
        let login = "/org/freedesktop/secrets/collection/login";
        Ring {
            collections: vec![Collection {
                path: login.to_owned(),
                is_locked: false,
                items: Vec::new(),
            }],
            default: Some(login.to_owned()),
            prompting: Prompting::Accepted,
            takes_plain: true,
            finds_locked: true,
            prompts_always: false,
            grants_each: false,
            has_session_collection: true,
            replaces: true,
            is_kwallet: false,
            clock: 100,
            wrong: HashMap::new(),
            beforehand: Vec::new(),
            meanwhile: Vec::new(),
            windows: Vec::new(),
            grants: HashSet::new(),
            prompts: HashMap::new(),
            sessions: Vec::new(),
            calls: Vec::new(),
            shown: Vec::new(),
            dismissed: 0,
            late: Vec::new(),
            last_number: 0,
        }
    }

    /// KeePassXC with its question before an app reads an item turned off.
    pub(super) fn keepassxc() -> Ring {
        Ring {
            finds_locked: false,
            prompts_always: true,
            has_session_collection: false,
            ..Ring::gnome()
        }
    }

    pub(super) fn kwallet() -> Ring {
        Ring {
            is_kwallet: true,
            has_session_collection: false,
            ..Ring::gnome()
        }
    }

    /// A second collection, which is not the default one.
    pub(super) fn add_collection(&mut self, name: &str, is_locked: bool) {
        self.collections.push(Collection {
            path: format!("/org/freedesktop/secrets/collection/{name}"),
            is_locked,
            items: Vec::new(),
        });
    }

    pub(super) fn lock_all(&mut self, is_locked: bool) {
        for collection in &mut self.collections {
            collection.is_locked = is_locked;
        }
    }

    /// Puts an item of `app` there without the half, in the collection with the number `at`.
    pub(super) fn plant(&mut self, at: usize, app: &str, name: &str, secret: &[u8]) -> String {
        let attributes = [
            ("xdg:schema", "framebind.secure_store"),
            ("app", app),
            ("name", name),
        ];
        let item = Item {
            path: self.new_path(&self.collections[at].path.clone()),
            attributes: attributes
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .into(),
            label: format!("{app}: {name}"),
            secret: secret.to_vec(),
            content_type: "application/octet-stream".to_owned(),
            modified: self.clock,
        };
        let path = item.path.clone();
        self.collections[at].items.push(item);
        path
    }

    /// Has `then` happen behind the next call of `method`, before its answer goes out. What is
    /// given twice for one method happens behind two calls of it.
    pub(super) fn behind(
        &mut self,
        method: &'static str,
        then: impl FnOnce(&mut Ring) + Send + 'static,
    ) {
        self.meanwhile.push((method, Box::new(then)));
    }

    /// The same, before the call is carried out.
    pub(super) fn ahead_of(
        &mut self,
        method: &'static str,
        then: impl FnOnce(&mut Ring) + Send + 'static,
    ) {
        self.beforehand.push((method, Box::new(then)));
    }

    /// The user says yes in every window that is still there.
    pub(super) fn say_yes_late(&mut self) {
        for path in std::mem::take(&mut self.windows) {
            self.remove(&path);
        }
    }

    pub(super) fn items(&self) -> impl Iterator<Item = &Item> {
        self.collections.iter().flat_map(|one| &one.items)
    }

    pub(super) fn secrets(&self) -> Vec<Vec<u8>> {
        self.items().map(|item| item.secret.clone()).collect()
    }

    /// Changes the item at `path`.
    pub(super) fn change(&mut self, path: &str, change: impl FnOnce(&mut Item)) {
        let mut items = self.collections.iter_mut().flat_map(|one| &mut one.items);
        change(
            items
                .find(|item| item.path == path)
                .expect("the item is there"),
        );
    }

    pub(super) fn remove(&mut self, path: &str) {
        for collection in &mut self.collections {
            collection.items.retain(|item| item.path != path);
        }
    }

    pub(super) fn count(&self, method: &str) -> usize {
        self.calls.iter().filter(|(name, _)| name == method).count()
    }

    /// Has every session forgotten, as a service does that ran out of them.
    pub(super) fn forget_sessions(&mut self) {
        self.sessions.clear();
    }

    /// Who called, each once.
    pub(super) fn callers(&self) -> Vec<String> {
        let callers: HashSet<_> = self.calls.iter().map(|(_, caller)| caller).collect();
        callers.into_iter().cloned().collect()
    }

    fn new_path(&mut self, parent: &str) -> String {
        self.last_number += 1;
        format!("{parent}/{}", self.last_number)
    }

    fn new_prompt(&mut self, pending: Pending) -> String {
        let path = self.new_path("/org/freedesktop/secrets/prompt");
        self.prompts.insert(path.clone(), pending);
        path
    }

    fn is_open_for(&self, path: &str, caller: &str) -> bool {
        let holder = self
            .collections
            .iter()
            .find(|one| one.items.iter().any(|item| item.path == path));
        let is_granted = || self.grants.contains(&(caller.to_owned(), path.to_owned()));
        holder.is_some_and(|one| !one.is_locked) && (!self.grants_each || is_granted())
    }

    /// Carries out what a prompt was for: the path that it answers with.
    fn accept(&mut self, pending: Pending, caller: &str) -> Option<String> {
        match pending {
            Pending::Unlock(paths) => {
                for collection in &mut self.collections {
                    if paths.contains(&collection.path) {
                        collection.is_locked = false;
                    }
                }
                let grants = paths.into_iter().map(|path| (caller.to_owned(), path));
                self.grants.extend(grants);
                None
            }
            Pending::MakeCollection => {
                self.add_collection("made", false);
                let path = self.collections.last().map(|one| one.path.clone());
                self.default.clone_from(&path);
                path
            }
            Pending::MakeItem {
                collection,
                item,
                replaces,
            } => {
                let path = self.store(&collection, item, replaces);
                self.grants.insert((caller.to_owned(), path.clone()));
                Some(path)
            }
            Pending::Delete(path) => {
                self.remove(&path);
                None
            }
        }
    }

    fn store(&mut self, collection: &str, mut item: Item, replaces: bool) -> String {
        item.modified = self.clock;
        item.path = self.new_path(collection);
        if self.is_kwallet && item.content_type.starts_with("text/") {
            item.secret = String::from_utf8_lossy(&item.secret).into_owned().into();
        }
        let mut collections = self.collections.iter_mut();
        let items = &mut collections
            .find(|one| one.path == collection)
            .expect("checked by the caller")
            .items;
        let same = items
            .iter_mut()
            .find(|old| replaces && old.attributes == item.attributes);
        match same {
            Some(old) => {
                item.path.clone_from(&old.path);
                *old = item.clone();
            }
            None => items.push(item.clone()),
        }
        item.path
    }
}

/// The answer to one call, with the signals that go out before it.
struct Answered {
    signals: Vec<Message>,
    answer: Option<Message>,
    leaves: bool,
}

type Reply = Result<Message, &'static str>;

fn paths(paths: &[String]) -> Vec<ObjectPath<'_>> {
    let path = |path: &'_ String| ObjectPath::try_from(path.clone()).expect("a path");
    paths.iter().map(path).collect()
}

fn path(path: &str) -> ObjectPath<'_> {
    ObjectPath::try_from(path).expect("a path")
}

fn completed(prompt: &str, is_dismissed: bool, made: Option<String>) -> Message {
    let made = made.map_or_else(
        || Variant::from(""),
        |made| Variant::from(ObjectPath::try_from(made).expect("a path")),
    );
    Message::signal(prompt, PROMPT, "Completed")
        .build(&(is_dismissed, made))
        .expect("the signal builds")
}

/// One call with what the keyring reads of it.
struct Call<'a> {
    message: &'a Message,
    header: Header<'a>,
    object: String,
    caller: String,
}

impl Call<'_> {
    fn reply<B: zbus::export::serde::Serialize + DynamicType>(&self, body: &B) -> Reply {
        let reply = Message::method_return(&self.header).build(body);
        Ok(reply.expect("the answer builds"))
    }
}

impl Ring {
    fn answer(&mut self, message: &Message) -> Answered {
        let header = message.header();
        let text = |part: Option<String>| part.expect("a call has it");
        let method = text(header.member().map(|name| name.to_string()));
        let call = Call {
            message,
            object: text(header.path().map(|path| path.to_string())),
            caller: text(header.sender().map(|name| name.to_string())),
            header: message.header(),
        };
        self.calls.push((method.clone(), call.caller.clone()));
        let mut answered = Answered {
            signals: Vec::new(),
            answer: None,
            leaves: false,
        };
        let first = self.beforehand.iter().position(|(name, _)| *name == method);
        if let Some(at) = first {
            (self.beforehand.remove(at).1)(self);
        }
        let wrong = self.wrong.get(self.name_of(&method, message)).copied();
        let reply = match wrong {
            Some(Wrong::Type) => call.reply(&(7_u8,)),
            Some(Wrong::Error(name)) => Err(name),
            Some(Wrong::Silence) => {
                self.late.push(message.clone());
                return answered;
            }
            Some(Wrong::Matches(count)) => {
                let found: Vec<_> = (0..count).map(|at| format!("/item/{at}")).collect();
                call.reply(&(paths(&found), paths(&[])))
            }
            Some(Wrong::LongPath(len)) => {
                let _ = self.create(&call);
                let long = format!("{}/{}", call.object, "a".repeat(len));
                let made = self.items().last().expect("it is made").path.clone();
                self.change(&made, |item| item.path.clone_from(&long));
                call.reply(&(path(&long), path("/")))
            }
            _ => self.carry_out(&method, &call, &mut answered),
        };
        let first = self.meanwhile.iter().position(|(name, _)| *name == method);
        if let Some(at) = first {
            (self.meanwhile.remove(at).1)(self);
        }
        let error = |name| {
            Message::error(&call.header, name)
                .build(&("a text of the service's",))
                .expect("the error builds")
        };
        answered.answer = Some(reply.unwrap_or_else(error));
        answered
    }

    /// A property is named by itself, since all have one method.
    fn name_of(&self, method: &str, message: &Message) -> &'static str {
        let property = message.body();
        let property = property.deserialize::<(&str, &str)>();
        let name = match (method, property) {
            ("Get", Ok((_, name))) => name.to_owned(),
            _ => method.to_owned(),
        };
        let known = self.wrong.keys().find(|known| **known == name);
        known.copied().unwrap_or("")
    }

    fn carry_out(&mut self, method: &str, call: &Call<'_>, answered: &mut Answered) -> Reply {
        match method {
            "OpenSession" => self.open_session(call),
            "Get" => self.property(call),
            "SearchItems" => self.search(call),
            "ReadAlias" => {
                let default = self.default.as_deref().unwrap_or("/");
                call.reply(&path(default))
            }
            "Unlock" => self.unlock(call),
            "CreateCollection" => {
                let prompt = self.new_prompt(Pending::MakeCollection);
                call.reply(&(path("/"), path(&prompt)))
            }
            "CreateItem" => self.create(call),
            "GetSecret" => self.secret(call),
            "SetSecret" => self.set_secret(call),
            "Delete" => self.delete(call),
            "Prompt" => self.prompt(call, answered),
            "Dismiss" => self.dismiss(call, answered),
            _ => Err("org.freedesktop.DBus.Error.UnknownMethod"),
        }
    }

    fn open_session(&mut self, call: &Call<'_>) -> Reply {
        let body = call.message.body();
        let (way, _): (&str, OwnedVariant) = body.deserialize().expect("the arguments");
        if way != "plain" || !self.takes_plain {
            return Err(NOT_SUPPORTED);
        }
        let session = self.new_path("/org/freedesktop/secrets/session");
        self.sessions.push((call.caller.clone(), session.clone()));
        call.reply(&(Variant::from(""), path(&session)))
    }

    fn property(&mut self, call: &Call<'_>) -> Reply {
        let body = call.message.body();
        let (_, name): (&str, &str) = body.deserialize().expect("the arguments");
        if name == "Collections" {
            let mut all: Vec<_> = self
                .collections
                .iter()
                .map(|one| one.path.clone())
                .collect();
            if self.has_session_collection {
                all.push(SESSION_COLLECTION.to_owned());
            }
            return call.reply(&Variant::from(paths(&all)));
        }
        if name == "Locked" && call.object == SESSION_COLLECTION && self.has_session_collection {
            return call.reply(&Variant::from(false));
        }
        if name == "Locked" {
            let mut collections = self.collections.iter();
            let found = collections.find(|one| one.path == call.object);
            let is_locked = found.ok_or(NO_SUCH_OBJECT)?.is_locked;
            return call.reply(&Variant::from(is_locked));
        }
        let found = self.items().find(|item| item.path == call.object);
        let item = found.ok_or(NO_SUCH_OBJECT)?;
        match name {
            "Modified" => call.reply(&Variant::from(item.modified)),
            "Attributes" => {
                let attributes: HashMap<_, _> = item.attributes.clone().into_iter().collect();
                call.reply(&Variant::from(attributes))
            }
            _ => Err("org.freedesktop.DBus.Error.UnknownProperty"),
        }
    }

    fn search(&mut self, call: &Call<'_>) -> Reply {
        let body = call.message.body();
        let wanted: HashMap<String, String> = body.deserialize().expect("the attributes");
        let (mut open, mut locked) = (Vec::new(), Vec::new());
        for collection in &self.collections {
            if collection.is_locked && !self.finds_locked {
                continue;
            }
            for item in &collection.items {
                let has =
                    |(key, value): (&String, &String)| item.attributes.get(key) == Some(value);
                if !wanted.iter().all(has) {
                    continue;
                }
                if self.is_open_for(&item.path, &call.caller) {
                    open.push(item.path.clone());
                } else {
                    locked.push(item.path.clone());
                }
            }
        }
        if self.wrong.get("SearchItems") == Some(&Wrong::Twice) {
            open.extend(open.clone());
        }
        call.reply(&(paths(&open), paths(&locked)))
    }

    fn unlock(&mut self, call: &Call<'_>) -> Reply {
        let body = call.message.body();
        let (objects,): (Vec<ObjectPath<'_>>,) = body.deserialize().expect("the arguments");
        let objects = objects.iter().map(|path| path.to_string()).collect();
        let prompt = self.new_prompt(Pending::Unlock(objects));
        call.reply(&(paths(&[]), path(&prompt)))
    }

    fn check_session(&self, call: &Call<'_>, session: &str) -> Result<(), &'static str> {
        let own = (call.caller.clone(), session.to_owned());
        if self.sessions.contains(&own) {
            Ok(())
        } else {
            Err(NO_SESSION)
        }
    }

    fn create(&mut self, call: &Call<'_>) -> Reply {
        type Sent<'a> = (ObjectPath<'a>, Vec<u8>, Vec<u8>, String);
        let body = call.message.body();
        let (properties, sent, replaces): (HashMap<String, OwnedVariant>, Sent<'_>, bool) =
            body.deserialize().expect("the arguments");
        self.check_session(call, sent.0.as_str())?;
        let mut collections = self.collections.iter();
        let found = collections.find(|one| one.path == call.object);
        let is_locked = found.ok_or(NO_SUCH_OBJECT)?.is_locked;
        if is_locked && !self.is_kwallet {
            return Err(IS_LOCKED);
        }
        let value = |name: &str| {
            let value = properties.get(&format!("org.freedesktop.Secret.Item.{name}"));
            value
                .expect("a new item has it")
                .try_clone()
                .expect("no file")
        };
        let attributes: HashMap<String, String> =
            value("Attributes").try_into().expect("a map of texts");
        let item = Item {
            path: String::new(),
            attributes: attributes.into_iter().collect(),
            label: value("Label").try_into().expect("a text"),
            // A wallet that closed meanwhile gets the item, and no bytes.
            secret: if is_locked { Vec::new() } else { sent.2 },
            content_type: sent.3,
            modified: 0,
        };
        let replaces = replaces && self.replaces;
        if !self.prompts_always {
            let made = self.store(&call.object, item, replaces);
            return call.reply(&(path(&made), path("/")));
        }
        let prompt = self.new_prompt(Pending::MakeItem {
            collection: call.object.clone(),
            item,
            replaces,
        });
        call.reply(&(path("/"), path(&prompt)))
    }

    /// The error of a call for the secret of the item, which `caller` may not make.
    fn check_item(&self, call: &Call<'_>) -> Result<(), &'static str> {
        if !self.items().any(|item| item.path == call.object) {
            return Err(NO_SUCH_OBJECT);
        }
        if self.is_open_for(&call.object, &call.caller) {
            Ok(())
        } else {
            Err(IS_LOCKED)
        }
    }

    fn secret(&mut self, call: &Call<'_>) -> Reply {
        let body = call.message.body();
        let session: ObjectPath<'_> = body.deserialize().expect("the session");
        self.check_session(call, session.as_str())?;
        let can_read = self.check_item(call);
        if can_read == Err(IS_LOCKED) && self.is_kwallet {
            let found = self.items().find(|item| item.path == call.object);
            let content_type = &found.expect("checked").content_type[..];
            return call.reply(&((session, &[0_u8; 0][..], &[0_u8; 0][..], content_type),));
        }
        can_read?;
        let found = self.items().find(|item| item.path == call.object);
        let item = found.ok_or(NO_SUCH_OBJECT)?;
        let (session, parameters): (_, &[u8]) = match self.wrong.get("Secret") {
            Some(Wrong::OtherSession) => (path("/another"), &[]),
            Some(Wrong::Parameters) => (session, &[1]),
            _ => (session, &[]),
        };
        call.reply(&((
            session,
            parameters,
            &item.secret[..],
            &item.content_type[..],
        ),))
    }

    fn set_secret(&mut self, call: &Call<'_>) -> Reply {
        type Sent<'a> = (ObjectPath<'a>, Vec<u8>, Vec<u8>, String);
        let body = call.message.body();
        let (sent,): (Sent<'_>,) = body.deserialize().expect("the arguments");
        self.check_session(call, sent.0.as_str())?;
        let can_write = self.check_item(call);
        if can_write == Err(IS_LOCKED) && self.is_kwallet {
            // It writes nothing, and says that it did.
            return call.reply(&());
        }
        can_write?;
        if self.refuses(&sent.2) {
            return Err(INVALID_ARGUMENTS);
        }
        let now = self.clock;
        self.change(&call.object, |item| {
            item.secret = sent.2;
            item.content_type = sent.3;
            item.modified = now;
        });
        call.reply(&())
    }

    fn delete(&mut self, call: &Call<'_>) -> Reply {
        let mut holders = self.collections.iter();
        let holder = holders.find(|one| one.items.iter().any(|item| item.path == call.object));
        if holder.ok_or(NO_SUCH_OBJECT)?.is_locked {
            // KWallet deletes nothing, and says that it did.
            return if self.is_kwallet {
                call.reply(&path("/"))
            } else {
                Err(IS_LOCKED)
            };
        }
        if self.prompts_always {
            let prompt = self.new_prompt(Pending::Delete(call.object.clone()));
            return call.reply(&path(&prompt));
        }
        self.remove(&call.object);
        call.reply(&path("/"))
    }

    fn prompt(&mut self, call: &Call<'_>, answered: &mut Answered) -> Reply {
        self.shown.push(call.object.clone());
        if let Some(Pending::MakeItem { item, .. }) = self.prompts.get(&call.object)
            && self.refuses(&item.secret)
        {
            self.leave_an_empty_item(call, answered)?;
            return call.reply(&());
        }
        match self.prompting {
            Prompting::Accepted if self.never_ends(&call.object) => {}
            Prompting::Accepted => {
                let pending = self.prompts.remove(&call.object).ok_or(NO_SUCH_OBJECT)?;
                let made = self.accept(pending, &call.caller);
                // Before the answer, as a service may: the half listens already.
                answered.signals.push(completed(&call.object, false, made));
            }
            Prompting::Dismissed => {
                self.prompts.remove(&call.object);
                answered.signals.push(completed(&call.object, true, None));
            }
            Prompting::Leaving => answered.leaves = true,
            Prompting::LeavingAnEmptyItem => {
                self.leave_an_empty_item(call, answered)?;
            }
            Prompting::Waiting | Prompting::AcceptedAtTheDismissal => {}
        }
        call.reply(&())
    }

    /// Whether KeePassXC finds one of its references in a secret.
    fn refuses(&self, secret: &[u8]) -> bool {
        self.prompts_always && secret.windows(5).any(|part| part == b"{REF:")
    }

    fn leave_an_empty_item(
        &mut self,
        call: &Call<'_>,
        answered: &mut Answered,
    ) -> Result<(), &'static str> {
        let mut pending = self.prompts.remove(&call.object).ok_or(NO_SUCH_OBJECT)?;
        if let Pending::MakeItem { item, .. } = &mut pending {
            item.secret.clear();
            item.content_type = "text/plain".to_owned();
        }
        self.accept(pending, &call.caller);
        answered.signals.push(completed(&call.object, true, None));
        Ok(())
    }

    /// KeePassXC opens the window of one database alone, and waits for the others too.
    fn never_ends(&self, prompt: &str) -> bool {
        let Some(Pending::Unlock(paths)) = self.prompts.get(prompt) else {
            return false;
        };
        let of_a_collection = |one: &&Collection| paths.contains(&one.path);
        let collections = self.collections.iter().filter(of_a_collection);
        self.prompts_always && collections.count() > 1
    }

    fn dismiss(&mut self, call: &Call<'_>, answered: &mut Answered) -> Reply {
        self.dismissed += 1;
        let pending = self.prompts.remove(&call.object).ok_or(NO_SUCH_OBJECT)?;
        let is_accepted = self.prompting == Prompting::AcceptedAtTheDismissal;
        if let Pending::Delete(path) = &pending
            && !is_accepted
        {
            self.windows.push(path.clone());
        }
        let made = is_accepted
            .then(|| self.accept(pending, &call.caller))
            .flatten();
        let end = completed(&call.object, !is_accepted, made);
        answered.signals.push(end);
        call.reply(&())
    }
}

/// The keyring on the bus.
pub(super) struct FakeKeyring {
    service: PortalService,
    ring: Arc<(Mutex<Ring>, Condvar)>,
}

impl FakeKeyring {
    /// Takes the service's name, also from a keyring that has it.
    pub(super) fn serve(address: &Address, ring: Ring, bench: &Bench) -> FakeKeyring {
        let ring = Arc::new((Mutex::new(ring), Condvar::new()));
        let (served, bench) = (Arc::clone(&ring), bench.clone());
        let answer = async move |connection: &Connection, message: Message| {
            bench.step();
            let answered = lock(&served.0).answer(&message);
            served.1.notify_all();
            for signal in answered.signals {
                let _ = connection.send(&signal).await;
            }
            if answered.leaves {
                let _ = zbus::Connection::clone(connection).close().await;
            } else if let Some(answer) = answered.answer {
                let _ = connection.send(&answer).await;
            }
        };
        FakeKeyring {
            service: PortalService::serve_as(SERVICE_NAME, address, answer),
            ring,
        }
    }

    pub(super) fn with<T>(&self, look: impl FnOnce(&mut Ring) -> T) -> T {
        look(&mut lock(&self.ring.0))
    }

    /// Waits until `is_so`.
    pub(super) fn wait_until(&self, what: &str, is_so: impl Fn(&Ring) -> bool) {
        let ring = lock(&self.ring.0);
        let waited = self
            .ring
            .1
            .wait_timeout_while(ring, LONG, |ring| !is_so(ring));
        let (_ring, waited) = waited.expect("no other thread panicked");
        assert!(!waited.timed_out(), "not in time: {what}");
    }

    /// Leaves the bus: the keyring as it was, for the next service.
    pub(super) fn leave(self) -> Ring {
        let next = self.with(|ring| {
            let next = Ring::gnome();
            Ring {
                collections: std::mem::take(&mut ring.collections),
                default: ring.default.clone(),
                finds_locked: ring.finds_locked,
                prompts_always: ring.prompts_always,
                grants_each: ring.grants_each,
                is_kwallet: ring.is_kwallet,
                has_session_collection: ring.has_session_collection,
                last_number: ring.last_number,
                ..next
            }
        });
        drop(self.service);
        next
    }

    /// Answers the calls that were left without an answer, as they came.
    pub(super) fn answer_late(&self) {
        let answers = self.with(|ring| {
            ring.wrong.clear();
            let late = std::mem::take(&mut ring.late);
            let answers = late.iter().map(|message| ring.answer(message).answer);
            answers.collect::<Vec<_>>()
        });
        for answer in answers.into_iter().flatten() {
            bounded(self.service.connection().send(&answer)).expect("the bus takes it");
        }
    }

    /// Tells everybody again that each prompt which ran ended, and that an item changed.
    pub(super) fn tell_everybody(&self) {
        let shown = self.with(|ring| ring.shown.clone());
        let changed = Message::signal(SERVICE_PATH, "org.freedesktop.Secret.Service", "Changed")
            .build(&())
            .expect("the signal builds");
        let ends = shown.iter().map(|prompt| completed(prompt, false, None));
        for signal in ends.chain([changed]) {
            bounded(self.service.connection().send(&signal)).expect("the bus takes it");
        }
    }

    pub(super) fn name(&self) -> String {
        self.service.name()
    }
}
