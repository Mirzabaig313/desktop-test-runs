//! The app's items: what is kept, found, stored and deleted.
//!
//! An item has three attributes, by which it is found: the schema, the app's id and the name.
//! **They are no secret:** KWallet writes them to a plain file. No byte of a secret is in one, nor
//! in the label.
//!
//! **Two items of one name.** A service can hold several, in two collections or from two programs
//! that wrote at once. The newest counts ([`by_age`]). A put writes over the newest, or makes a new
//! item where there is none, and then deletes the older ones. It deletes an item only while a newer
//! one is there, and looks again after it: when nothing is left it stores once more.
//!
//! **What an answer proves.** A keyring can lock between any two calls, and says little of it. So
//! "nothing" is said only when the collections are open behind the search too, and a write or a
//! delete counts only when its collection is open behind it: KWallet answers both with success on a
//! wallet that closed.
//!
//! **A window that stays.** KeePassXC keeps the window of a deletion open after its dismissal, and
//! a late "yes" there deletes the item, with whatever was written over it since. So an item with
//! such a window is left alone from then on: a put makes a new one beside it. The process remembers
//! which.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use framebind_plugin_secure_store::platform::Kept;
use framebind_plugin_secure_store::{MAX_SECRETS, Secret};
use zbus::message::{Builder, Message};
use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

use super::line::{Failure, Line, read, request};
use super::link::{Link, Session};
use super::prompt::Patience;
use super::{Bounds, Progress};
use crate::service_rules::{
    CONTENT_TYPE, NoSecret, Standing, by_age, is_within_the_cap, read_secret, standing,
};

pub(super) const SERVICE_PATH: &str = "/org/freedesktop/secrets";
pub(super) const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// The alias of the collection that new items go to.
pub(super) const DEFAULT: &str = "default";

/// The attributes of an item. Another one, or another value of the first, would find none of the
/// secrets that are stored.
const SCHEMA_ATTRIBUTE: &str = "xdg:schema";
const SCHEMA: &str = "framebind.secure_store";
const APP_ATTRIBUTE: &str = "app";
const NAME_ATTRIBUTE: &str = "name";

/// The most collections that a service may show. Each is asked whether it is locked.
const MAX_COLLECTIONS: usize = 256;

/// How often a put begins when what it wrote was deleted by a program beside it.
const MAX_PUT_ROUNDS: usize = 3;

/// The path that stands for "no object" and "no prompt".
pub(super) fn is_no_object(path: &ObjectPath<'_>) -> bool {
    path.as_str() == "/"
}

/// The collections of the service, each with whether it is locked.
pub(super) struct Collections(Vec<(OwnedObjectPath, bool)>);

impl Collections {
    pub(super) fn locked(&self) -> Vec<OwnedObjectPath> {
        let locked = self.0.iter().filter(|(_, is_locked)| *is_locked);
        locked.map(|(path, _)| path.clone()).collect()
    }

    /// None at all is as good as a locked one: `unlock` makes the first.
    fn has_locked(&self) -> bool {
        self.0.is_empty() || self.0.iter().any(|(_, is_locked)| *is_locked)
    }

    /// Counts what was there `before` and is not any more as locked: KeePassXC takes a database
    /// away whose tab is closed.
    fn with_lost_of(mut self, before: Collections) -> Collections {
        for (path, _) in before.0 {
            if !self.0.iter().any(|(known, _)| *known == path) {
                self.0.push((path, true));
            }
        }
        self
    }

    /// Whether each of `items` is in a collection that is open now, where it was one of `before`.
    /// The path of an item begins with its collection's; for a service that names them otherwise
    /// nothing may be locked.
    fn still_have(&self, before: &Collections, items: &[OwnedObjectPath]) -> bool {
        items.iter().all(|item| {
            let parent = item.rsplit_once('/').map_or("", |(parent, _)| parent);
            let is_parent = |(path, _): &&(OwnedObjectPath, bool)| path.as_str() == parent;
            if before.0.iter().any(|one| is_parent(&one)) {
                self.0
                    .iter()
                    .find(is_parent)
                    .is_some_and(|(_, is_locked)| !is_locked)
            } else {
                !self.has_locked()
            }
        })
    }

    fn has_open(&self) -> bool {
        self.0.iter().any(|(_, is_locked)| !is_locked)
    }

    fn is_open(&self, path: &ObjectPath<'_>) -> bool {
        self.0
            .iter()
            .any(|(known, is_locked)| **known == *path && !is_locked)
    }
}

/// What a search found.
pub(super) struct Found {
    /// As they were behind the search.
    collections: Collections,
    /// A collection that is not shown can hold an item: there is no default one. GNOME Keyring does
    /// not show a file that it cannot read, and has the collection `session` all the same.
    may_miss_one: bool,
    open: Vec<OwnedObjectPath>,
    pub(super) locked: Vec<OwnedObjectPath>,
}

impl Found {
    fn standing(&self) -> Standing {
        standing(self.open.len(), self.locked.len(), self.may_hide_one())
    }

    fn may_hide_one(&self) -> bool {
        self.may_miss_one || self.collections.has_locked()
    }

    /// Whether nothing is locked or missing that could hold an item of the app's.
    pub(super) fn is_all_open(&self) -> bool {
        self.locked.is_empty() && !self.may_hide_one()
    }
}

/// An open item with the time of its last change.
struct Dated {
    path: OwnedObjectPath,
    modified: u64,
}

impl Dated {
    fn age(&self) -> (u64, &str) {
        (self.modified, self.path.as_str())
    }
}

/// One call's use of the service.
pub(super) struct Keyring {
    link: Arc<Link>,
    pub(super) line: Line,
    session: Arc<Session>,
    app: String,
    bounds: Bounds,
    /// An `unlock` ran a prompt.
    pub(super) has_shown_window: bool,
}

impl Keyring {
    pub(super) async fn open(
        link: &Arc<Link>,
        app: &str,
        bounds: Bounds,
    ) -> Result<Keyring, Failure> {
        let (line, session) = link.session(bounds.step_ms).await?;
        Ok(Keyring {
            link: Arc::clone(link),
            line,
            session,
            app: app.to_owned(),
            bounds,
            has_shown_window: false,
        })
    }

    /// Has the next try make a new connection.
    pub(super) fn give_up(&self) {
        self.line.give_up();
    }

    /// The service's own connection name.
    pub(super) fn owner(&self) -> &str {
        &self.session.owner
    }

    /// Asks the service.
    pub(super) async fn ask(&mut self, request: zbus::Result<Message>) -> Result<Message, Failure> {
        self.line.ask(&self.session.owner, request).await
    }

    /// The start of a call of the service's own object.
    pub(super) fn to_service(&self, method: &'static str) -> Builder<'_> {
        static PATH: ObjectPath<'static> = ObjectPath::from_static_str_unchecked(SERVICE_PATH);
        request(self.owner(), &PATH, SERVICE, method)
    }

    async fn property(
        &mut self,
        path: &ObjectPath<'_>,
        interface: &'static str,
        name: &'static str,
    ) -> Result<OwnedVariant, Failure> {
        let get = request(self.owner(), path, PROPERTIES, "Get").build(&(interface, name));
        let answer = self.ask(get).await?;
        read(&answer.body())
    }

    /// Every collection, with whether it is locked.
    pub(super) async fn collections(&mut self) -> Result<Collections, Failure> {
        let service = ObjectPath::from_static_str_unchecked(SERVICE_PATH);
        let paths = self.property(&service, SERVICE, "Collections").await?;
        let paths = Vec::<OwnedObjectPath>::try_from(paths).map_err(|_| Failure::Malformed)?;
        if paths.len() > MAX_COLLECTIONS {
            return Err(Failure::Malformed);
        }
        let mut collections = Vec::with_capacity(paths.len());
        for path in paths {
            match self.is_locked(&path).await {
                Ok(is_locked) => collections.push((path, is_locked)),
                // Deleted since the list was given.
                Err(Failure::Gone) => {}
                Err(failure) => return Err(failure),
            }
        }
        Ok(Collections(collections))
    }

    async fn is_locked(&mut self, collection: &ObjectPath<'_>) -> Result<bool, Failure> {
        let value = self.property(collection, COLLECTION, "Locked").await?;
        bool::try_from(value).map_err(|_| Failure::Malformed)
    }

    /// The collection that new items go to; `None` when there is none.
    pub(super) async fn default_collection(&mut self) -> Result<Option<OwnedObjectPath>, Failure> {
        let ask = self.to_service("ReadAlias").build(&(DEFAULT,));
        let answer = self.ask(ask).await?;
        let path: OwnedObjectPath = read(&answer.body())?;
        Ok(Some(path).filter(|path| !is_no_object(path)))
    }

    /// The default collection, when it is open.
    async fn open_default(
        &mut self,
        collections: &Collections,
    ) -> Result<Option<OwnedObjectPath>, Failure> {
        let default = self.default_collection().await?;
        Ok(default.filter(|path| collections.is_open(path)))
    }

    /// The attributes of the item `name`, or those that every item of the app has.
    fn attributes<'a>(&'a self, name: Option<&'a str>) -> HashMap<&'a str, &'a str> {
        let mut attributes =
            HashMap::from([(SCHEMA_ATTRIBUTE, SCHEMA), (APP_ATTRIBUTE, &self.app)]);
        if let Some(name) = name {
            attributes.insert(NAME_ATTRIBUTE, name);
        }
        attributes
    }

    /// The items of `name`, or all of the app's.
    ///
    /// With no collection open nothing is searched: a search can open KeePassXC's window. The
    /// collections are read again behind the search, since one that locks before it hides its
    /// items.
    pub(super) async fn find(&mut self, name: Option<&str>) -> Result<Found, Failure> {
        let before = self.collections().await?;
        let (mut open, mut locked) = (Vec::new(), Vec::new());
        if before.has_open() {
            (open, locked) = self.search(name).await?;
        }
        let collections = if before.has_locked() {
            before
        } else {
            self.collections().await?.with_lost_of(before)
        };
        // Asked where it can change the answer: "nothing", and "nothing is left" of a clear.
        let is_told_apart = locked.is_empty() && (open.is_empty() || name.is_none());
        let may_miss_one = is_told_apart
            && !collections.has_locked()
            && self.default_collection().await?.is_none();
        Ok(Found {
            collections,
            may_miss_one,
            open,
            locked,
        })
    }

    /// The open and the locked items that the service gives.
    async fn search(
        &mut self,
        name: Option<&str>,
    ) -> Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>), Failure> {
        let search = self
            .to_service("SearchItems")
            .build(&(self.attributes(name),));
        let answer = self.ask(search).await.map_err(Failure::of_an_item)?;
        let body = answer.body();
        let (mut open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            read(&body).map_err(Failure::of_an_item)?;
        if !is_within_the_cap(open.len(), locked.len()) {
            return Err(Failure::Damaged);
        }
        // An item counts once: a put deletes every other one of its name.
        let mut seen = HashSet::new();
        open.retain(|path| seen.insert(path.clone()));
        Ok((open, locked))
    }

    /// The items at `paths` with their times, the newest last. One that is gone meanwhile is left
    /// out.
    async fn dated(&mut self, paths: Vec<OwnedObjectPath>) -> Result<Vec<Dated>, Failure> {
        let mut items = Vec::with_capacity(paths.len());
        for path in paths {
            let modified = match self.property(&path, ITEM, "Modified").await {
                Ok(value) => u64::try_from(value).map_err(|_| Failure::Damaged)?,
                Err(Failure::Gone) => continue,
                Err(failure) => return Err(failure.of_an_item()),
            };
            items.push(Dated { path, modified });
        }
        items.sort_by(|a, b| by_age(a.age(), b.age()));
        Ok(items)
    }

    /// What a put of `name` would find.
    pub(super) async fn look(&mut self, name: &str) -> Result<Kept, Failure> {
        let found = self.find(Some(name)).await?;
        match found.standing() {
            // An item that never got its secret is as good as none.
            Standing::Open if found.open.iter().all(|path| self.link.is_hollow(path)) => {
                Ok(Kept::Nothing)
            }
            Standing::Open => Ok(Kept::Secret),
            Standing::Nothing => Ok(Kept::Nothing),
            Standing::Locked => Err(Failure::Locked),
            // A second keyring that stays locked keeps no put from the open one.
            Standing::MaybeLocked => match self.open_default(&found.collections).await? {
                Some(_) => Ok(Kept::Nothing),
                None => Err(Failure::Locked),
            },
        }
    }

    /// How many names the app has. Below the cap an item of a name that has two counts twice, which
    /// changes no answer of the engine's and saves a call for each item.
    pub(super) async fn count(&mut self) -> Result<usize, Failure> {
        let found = self.find(None).await?;
        let items = found.open.len() + found.locked.len();
        if items < MAX_SECRETS {
            return Ok(items);
        }
        let mut names = HashSet::new();
        for path in found.open.iter().chain(&found.locked) {
            let attributes = match self.property(path, ITEM, "Attributes").await {
                Ok(attributes) => attributes,
                Err(Failure::Gone) => continue,
                Err(failure) => return Err(failure.of_an_item()),
            };
            let mut attributes =
                HashMap::<String, String>::try_from(attributes).map_err(|_| Failure::Damaged)?;
            names.extend(attributes.remove(NAME_ATTRIBUTE));
        }
        Ok(names.len())
    }

    /// The secret of `name`, or `None` when the service shows none and nothing that could hold one
    /// is locked.
    pub(super) async fn get(&mut self, name: &str) -> Result<Option<Secret>, Failure> {
        let found = self.find(Some(name)).await?;
        match found.standing() {
            Standing::Nothing => return Ok(None),
            Standing::MaybeLocked | Standing::Locked => return Err(Failure::Locked),
            Standing::Open => {}
        }
        let may_hide_one = found.may_hide_one();
        let mut items = self.dated_if_several(found.open).await?;
        if items.is_empty() {
            // All of them went since the search: the next call says "none", if that is so.
            return Err(Failure::Unavailable);
        }
        let mut newest: Option<(u64, Secret)> = None;
        while let Some(item) = items.pop() {
            if newest.as_ref().is_some_and(|(at, _)| *at != item.modified) {
                break;
            }
            // One that never got its secret says nothing of the older ones.
            let Some(secret) = self.secret_of(&item.path).await? else {
                continue;
            };
            match &newest {
                Some((_, first)) if first.expose() != secret.expose() => {
                    return Err(Failure::Damaged);
                }
                Some(_) => {}
                None => newest = Some((item.modified, secret)),
            }
        }
        if let Some((_, secret)) = newest {
            return Ok(Some(secret));
        }
        // Items without a secret are as good as none, and "none" has to be certain here too.
        if may_hide_one || self.default_collection().await?.is_none() {
            return Err(Failure::Locked);
        }
        Ok(None)
    }

    /// The items at `paths`, the newest last. One alone is not asked for its time.
    async fn dated_if_several(
        &mut self,
        paths: Vec<OwnedObjectPath>,
    ) -> Result<Vec<Dated>, Failure> {
        if paths.len() > 1 {
            return self.dated(paths).await;
        }
        let only = paths.into_iter().map(|path| Dated { path, modified: 0 });
        Ok(only.collect())
    }

    /// The secret of one item; `None` for an item that never got one.
    async fn secret_of(&mut self, item: &OwnedObjectPath) -> Result<Option<Secret>, Failure> {
        let get = request(self.owner(), item, ITEM, "GetSecret").build(&(&self.session.path,));
        let answer = self.ask(get).await;
        if matches!(answer, Err(Failure::TimedOut)) {
            // The answer can still come, with the secret, and would wait in the connection, unread
            // and out of reach of any wipe, until the next call. It goes with the connection.
            self.give_up();
        }
        let answer = answer.map_err(Failure::of_an_item)?;
        let body = answer.body();
        let (session, parameters, value, content_type): (ObjectPath<'_>, &[u8], &[u8], &str) =
            read(&body).map_err(Failure::of_an_item)?;
        if session != *self.session.path {
            return Err(Failure::Damaged);
        }
        let secret = read_secret(parameters, value, content_type);
        let is_hollow = matches!(secret, Err(NoSecret::NeverWritten));
        self.link.note_hollow(item, is_hollow);
        match secret {
            Ok(secret) => Ok(Some(secret)),
            Err(NoSecret::NeverWritten) => Ok(None),
            Err(NoSecret::Damaged) => Err(Failure::Damaged),
            // KWallet answers so when the wallet closed since it was asked.
            Err(NoSecret::Empty) if self.collections().await?.has_locked() => Err(Failure::Locked),
            Err(NoSecret::Empty) => Err(Failure::Damaged),
        }
    }

    /// Keeps `secret` under `name`.
    pub(super) async fn put(
        &mut self,
        name: &str,
        secret: &Secret,
        progress: &mut Progress,
    ) -> Result<(), Failure> {
        for _ in 0..MAX_PUT_ROUNDS {
            let mut found = self.find(Some(name)).await?;
            let standing = found.standing();
            if standing == Standing::Locked {
                return Err(Failure::Locked);
            }
            let has_window = found.open.iter().any(|path| self.link.has_window(path));
            found.open.retain(|path| !self.link.has_window(path));
            let written = if found.open.is_empty() {
                let default = self.open_default(&found.collections).await?;
                let default = default.ok_or(Failure::Locked)?;
                // Told to replace, the service would write over the item that has a window.
                let replaces = !has_window;
                let made = self.create(&default, name, secret, replaces, progress);
                vec![made.await?]
            } else {
                self.write_over(found.open, secret, progress).await?
            };
            // Empty: what was there went meanwhile.
            if !written.is_empty() && self.settle(&written, name, &found.collections).await? {
                return Ok(());
            }
        }
        Err(Failure::Unavailable)
    }

    /// Writes over the newest of the items at `paths` and deletes the others: the path that was
    /// written, then the deleted ones. Empty when none is there any more.
    async fn write_over(
        &mut self,
        paths: Vec<OwnedObjectPath>,
        secret: &Secret,
        progress: &mut Progress,
    ) -> Result<Vec<OwnedObjectPath>, Failure> {
        let items = self.dated_if_several(paths).await?;
        let mut newest_first = items.into_iter().rev().map(|item| item.path);
        let Some(newest) = newest_first.next() else {
            return Ok(Vec::new());
        };
        let set = request(self.owner(), &newest, ITEM, "SetSecret").build(&(self.sent(secret),));
        match self.ask(set).await {
            Ok(_) => progress.may_have_stored = true,
            Err(Failure::Gone) => return Ok(Vec::new()),
            // KeePassXC takes no secret with one of its references in it, and says so before it
            // changes the old one. For a new item its prompt ends as refused.
            Err(Failure::NotTaken) => return Err(Failure::Refused),
            Err(failure) => {
                progress.may_have_stored |= failure != Failure::Locked;
                return Err(failure);
            }
        }
        self.link.note_hollow(&newest, false);
        let mut touched = vec![newest];
        // They were older before the write, whatever the clock said since.
        for older in newest_first {
            self.delete_item(&older).await?;
            touched.push(older);
        }
        Ok(touched)
    }

    /// Makes a new item in `collection`. A service that finds one of the same attributes there
    /// writes over that one when it `replaces`, so two programs that make one at once end with one.
    async fn create(
        &mut self,
        collection: &ObjectPath<'_>,
        name: &str,
        secret: &Secret,
        replaces: bool,
        progress: &mut Progress,
    ) -> Result<OwnedObjectPath, Failure> {
        let properties = HashMap::from([
            (
                "org.freedesktop.Secret.Item.Label",
                // KWallet reads a label that ends in `__<number>_` as a numbered copy of another.
                Variant::from(format!("{name} ({})", self.app)),
            ),
            (
                "org.freedesktop.Secret.Item.Attributes",
                Variant::from(self.attributes(Some(name))),
            ),
        ]);
        let create = request(self.owner(), collection, COLLECTION, "CreateItem").build(&(
            properties,
            self.sent(secret),
            replaces,
        ));
        let created = self.finish_create(create).await;
        progress.may_have_stored |= !matches!(created, Err(Failure::Locked | Failure::Refused));
        created
    }

    async fn finish_create(
        &mut self,
        create: zbus::Result<Message>,
    ) -> Result<OwnedObjectPath, Failure> {
        let answer = self.ask(create).await?;
        let (item, prompt): (OwnedObjectPath, OwnedObjectPath) = read(&answer.body())?;
        let made = if is_no_object(&prompt) {
            Some(item)
        } else {
            let patience = Patience::AtMost(self.bounds.prompt_ms);
            self.run_prompt(&prompt, patience).await?
        };
        made.filter(|path| !is_no_object(path))
            .ok_or(Failure::Malformed)
    }

    /// A secret as the service takes it: the session, no parameters, the bytes and their type.
    fn sent<'a>(
        &'a self,
        secret: &'a Secret,
    ) -> (
        &'a ObjectPath<'static>,
        &'static [u8],
        &'a [u8],
        &'static str,
    ) {
        (&self.session.path, &[], secret.expose(), CONTENT_TYPE)
    }

    /// Looks at what a put left: `written`, of which the first was written and the others deleted.
    ///
    /// Deletes what a program beside this one stored under `name` before it. `false` when nothing
    /// is there: that program deleted what was written. It is [`Failure::Locked`] when a collection
    /// that was written to is not open any more, so that nobody knows what became of the write.
    async fn settle(
        &mut self,
        written: &[OwnedObjectPath],
        name: &str,
        before: &Collections,
    ) -> Result<bool, Failure> {
        let mut found = self.find(Some(name)).await?;
        if !found.collections.still_have(before, written) {
            return Err(Failure::Locked);
        }
        if found.open.is_empty() {
            return Ok(!found.locked.is_empty());
        }
        found.open.retain(|path| !self.link.has_window(path));
        if found.open.iter().all(|path| *path == written[0]) {
            return Ok(true);
        }
        let mut items = self.dated(found.open).await?;
        // Without its own, another program's took its place.
        let own = items.iter().position(|item| item.path == written[0]);
        items.truncate(own.unwrap_or(0));
        if items.is_empty() {
            return Ok(true);
        }
        let mut deleted = Vec::with_capacity(items.len());
        for item in items {
            self.delete_item(&item.path).await?;
            deleted.push(item.path);
        }
        let left = self.find(Some(name)).await?;
        if !left.collections.still_have(before, &deleted) {
            return Err(Failure::Locked);
        }
        Ok(!left.open.is_empty() || !left.locked.is_empty())
    }

    /// Deletes every item of `name`; whether one was there.
    pub(super) async fn delete(
        &mut self,
        name: &str,
        progress: &mut Progress,
    ) -> Result<bool, Failure> {
        let found = self.find(Some(name)).await?;
        match found.standing() {
            Standing::MaybeLocked | Standing::Locked => return Err(Failure::Locked),
            Standing::Nothing | Standing::Open => {}
        }
        // Before the calls: when the service is lost in one, the item can be gone already.
        progress.has_deleted |= !found.open.is_empty();
        self.delete_all(&found).await?;
        Ok(progress.has_deleted)
    }

    /// Deletes every open item of the app's. When something is locked it says so after that.
    pub(super) async fn clear(&mut self) -> Result<(), Failure> {
        let found = self.find(None).await?;
        self.delete_all(&found).await?;
        if found.is_all_open() {
            Ok(())
        } else {
            Err(Failure::Locked)
        }
    }

    /// Deletes what is open of `found`, and looks that it was open until then.
    async fn delete_all(&mut self, found: &Found) -> Result<(), Failure> {
        for path in &found.open {
            self.delete_item(path).await?;
        }
        if found.open.is_empty()
            || self
                .collections()
                .await?
                .still_have(&found.collections, &found.open)
        {
            Ok(())
        } else {
            Err(Failure::Locked)
        }
    }

    /// Deletes the item at `path`, also when it is gone already.
    async fn delete_item(&mut self, path: &OwnedObjectPath) -> Result<(), Failure> {
        let delete = request(self.owner(), path, ITEM, "Delete").build(&());
        let answer = match self.ask(delete).await {
            Err(Failure::Gone) => return Ok(()),
            answer => answer?,
        };
        let prompt: OwnedObjectPath = read(&answer.body())?;
        if is_no_object(&prompt) {
            return Ok(());
        }
        // KeePassXC gives one for every item, and deletes nothing until it ran.
        let patience = Patience::AtMost(self.bounds.prompt_ms);
        let ended = self.run_prompt(&prompt, patience).await.map(drop);
        if !matches!(ended, Ok(()) | Err(Failure::Refused)) {
            // Its window can be there still.
            self.link.note_window(path);
        }
        ended
    }
}
