//! The portal the test serves on a private bus, with the screen of the desktop behind it. It is of
//! version 1 or 2, or Plasma's, and works, fails or is late as the test says. The time that a late
//! post takes is the test's own.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use framebind_portal::Connection;
use framebind_portal::notification::Notices;
use framebind_portal::notification::testing::lose_connection;
use framebind_portal::{PORTAL, PORTAL_PATH};
use zbus::Address;
use zbus::Variant;
use zbus::fdo::DBusProxy;
use zbus::message::Message;

use super::super::SLOTS;
use super::fixture::{LONG, Peer, PortalService, bounded, lock};
use super::name;

/// The portal's interface for notifications.
pub(super) const NOTIFICATION: &str = "org.freedesktop.portal.Notification";

/// What the portal does with a post.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Adding {
    /// Shows it and answers.
    Works,
    /// Answers, and has not shown it when its removal comes, which finds nothing. It lands so many
    /// milliseconds of [`FakePortal::pass`] after that removal, or before the next post of its
    /// name. On Plasma the calls of one name are carried out in their order all the same,
    /// since a post that lands between the removal of a show and its post would stay there.
    Overtaken(u64),
    /// Neither, until [`FakePortal::settle`].
    Held,
    /// Shows it, and answers at [`FakePortal::settle`].
    Unanswered,
    /// Answers the error of this name.
    Error(&'static str),
    /// Shows it, and the half's connection is lost. The next one works.
    ThenLost,
}

/// What the portal does with a removal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Removing {
    Works,
    /// Carries it out, and answers at [`FakePortal::settle`].
    Unanswered,
    Error(&'static str),
}

/// The keys of a notification, each value with its type and as `zvariant` writes it.
pub(super) type Keys = BTreeMap<String, String>;

/// A notification on screen.
struct Shown {
    /// The name it was posted under.
    name: String,
    /// The portal knows no name for it any more: no removal reaches it.
    is_forgotten: bool,
    keys: Keys,
    /// When the notification server's number for it is with the portal. The GTK and the KDE portal
    /// cannot close it before: a removal then forgets the name and closes nothing.
    numbered_at: Instant,
}

/// A post that is not on screen.
struct Late {
    name: String,
    keys: Keys,
    /// How long after its removal it lands, for one that was answered.
    lands_after_ms: Option<u64>,
    /// When it lands: known once its removal came.
    due_ms: Option<u64>,
    /// Set when it has no answer.
    message: Option<Message>,
}

/// A call that the portal got.
pub(super) struct Got {
    pub(super) name: String,
    /// Empty for a removal.
    pub(super) keys: Keys,
    pub(super) at: Instant,
}

/// An answer that is to be sent.
struct Reply {
    message: Message,
    answer: Answer,
}

enum Answer {
    Done,
    Version(u32),
    Error(&'static str),
}

/// The portal, and what the user sees.
pub(super) struct Desk {
    pub(super) version: u32,
    /// Every post is a new notification, as the KDE portal makes it, and its name is the newest's
    /// alone.
    pub(super) stacks: bool,
    pub(super) number_after: Duration,
    /// The program that takes its place knows no name of what is on screen, as the GTK and the KDE
    /// portal, which keep them in memory only.
    pub(super) forgets: bool,
    /// It does not answer the registration of the app's id.
    pub(super) ignores_app: bool,
    /// Its registry for app ids is not there, or refuses the app: the error it answers.
    pub(super) registry_error: Option<&'static str>,
    pub(super) adding: Adding,
    pub(super) removing: Removing,
    /// It reads no call until [`FakePortal::settle`], and carries them out in their order then, but
    /// for those of a caller that left the bus.
    pub(super) is_frozen: bool,
    /// After how many calls it works again.
    pub(super) calls_left: Option<u32>,
    now_ms: u64,
    unread: Vec<Message>,
    unanswered: Vec<Message>,
    late: Vec<Late>,
    /// On screen, the oldest first.
    shown: Vec<Shown>,
    pub(super) added: Vec<Got>,
    pub(super) removed: Vec<Got>,
    /// The caller of each call.
    pub(super) callers: Vec<String>,
    /// The half's connection goes now.
    loses_connection: bool,
}

impl Desk {
    fn new(version: u32, stacks: bool) -> Desk {
        Desk {
            version,
            stacks,
            number_after: Duration::ZERO,
            forgets: false,
            ignores_app: false,
            registry_error: None,
            adding: Adding::Works,
            removing: Removing::Works,
            is_frozen: false,
            calls_left: None,
            now_ms: 0,
            unread: Vec::new(),
            unanswered: Vec::new(),
            late: Vec::new(),
            shown: Vec::new(),
            added: Vec::new(),
            removed: Vec::new(),
            callers: Vec::new(),
            loses_connection: false,
        }
    }

    /// Puts a notification on screen, in the place of the one of its name, or beside it.
    fn post(&mut self, name: String, keys: Keys, number_after: Duration) {
        let numbered_at = Instant::now() + number_after;
        let mut named = self.shown.iter_mut();
        let known = named.find(|shown| shown.name == name && !shown.is_forgotten);
        match known {
            Some(known) if !self.stacks => {
                known.keys = keys;
                known.numbered_at = numbered_at;
                return;
            }
            Some(older) => older.is_forgotten = true,
            None => {}
        }
        self.shown.push(Shown {
            name,
            is_forgotten: false,
            keys,
            numbered_at,
        });
    }

    fn remove(&mut self, name: &str) {
        let named = |shown: &Shown| shown.name == name && !shown.is_forgotten;
        let Some(at) = self.shown.iter().position(named) else {
            return;
        };
        if Instant::now() < self.shown[at].numbered_at {
            self.shown[at].is_forgotten = true;
        } else {
            self.shown.remove(at);
        }
    }

    /// Puts the late posts on screen for which `lands` is true, in their order, and answers those
    /// that have no answer.
    fn land(&mut self, lands: impl Fn(&Late) -> bool) -> Vec<Reply> {
        let late = std::mem::take(&mut self.late);
        let (landing, late) = late.into_iter().partition(|post| lands(post));
        self.late = late;
        let mut replies = Vec::new();
        for post in landing {
            // The hold of a removal counts from the answer, so one that was answered before it
            // landed has its number by the time that the half may count on.
            let number_after = match post.message {
                Some(_) => self.number_after,
                None => Duration::ZERO,
            };
            self.post(post.name, post.keys, number_after);
            replies.extend(post.message.map(|message| Reply {
                message,
                answer: Answer::Done,
            }));
        }
        replies
    }

    /// Everything works from here on: what was not read is carried out, and what has no answer gets
    /// one.
    fn settle(&mut self) -> Vec<Reply> {
        self.adding = Adding::Works;
        self.removing = Removing::Works;
        self.is_frozen = false;
        self.calls_left = None;
        let mut replies = self.land(|post| post.message.is_some());
        for message in std::mem::take(&mut self.unanswered) {
            let answer = Answer::Done;
            replies.push(Reply { message, answer });
        }
        for message in std::mem::take(&mut self.unread) {
            replies.extend(self.carry_out(message));
        }
        replies
    }

    /// The portal's program is gone: only what it answered lands, and the next one works.
    fn lose_calls(&mut self) {
        self.unread.clear();
        self.unanswered.clear();
        self.late.retain(|post| post.message.is_none());
        self.land(|_| true);
        self.settle();
        for shown in &mut self.shown {
            shown.is_forgotten |= self.forgets;
        }
    }

    /// How many notifications are on screen that were posted for `id`.
    pub(super) fn count_of(&self, id: u32) -> usize {
        let name = name(id);
        self.shown.iter().filter(|shown| shown.name == name).count()
    }

    /// A call came.
    fn take(&mut self, message: Message) -> Vec<Reply> {
        let mut replies = if self.is_frozen {
            self.unread.push(message);
            Vec::new()
        } else {
            self.carry_out(message)
        };
        if let Some(left) = &mut self.calls_left {
            *left = left.saturating_sub(1);
            if *left == 0 {
                replies.extend(self.settle());
            }
        }
        replies
    }

    fn carry_out(&mut self, message: Message) -> Vec<Reply> {
        let member = message.header().member().map(ToString::to_string);
        match member.as_deref() {
            Some("AddNotification") => self.add(message),
            Some("RemoveNotification") => self.take_away(message),
            Some("Get") => vec![Reply {
                message,
                answer: Answer::Version(self.version),
            }],
            Some("Register") if self.ignores_app => Vec::new(),
            Some("Register") => vec![Reply {
                message,
                answer: self.registry_error.map_or(Answer::Done, Answer::Error),
            }],
            other => panic!("no method of the portal's: {other:?}"),
        }
    }

    fn add(&mut self, message: Message) -> Vec<Reply> {
        let (name, keys) = read_post(&message);
        self.added.push(Got {
            name: name.clone(),
            keys: keys.clone(),
            at: Instant::now(),
        });
        if self.version < 2 && keys.contains_key("display-hint") {
            let answer = Answer::Error("org.freedesktop.portal.Error.InvalidArgument");
            return vec![Reply { message, answer }];
        }
        if let Adding::Error(error) = self.adding {
            let answer = Answer::Error(error);
            return vec![Reply { message, answer }];
        }
        // What is on its way under a name lands before what is posted later.
        let mut replies = self.land(|post| post.name == name);
        let (lands_after_ms, held) = match self.adding {
            Adding::Overtaken(after_ms) => (Some(after_ms), None),
            Adding::Held => (None, Some(message.clone())),
            adding => {
                self.post(name, keys, self.number_after);
                if adding == Adding::Works {
                    let answer = Answer::Done;
                    replies.push(Reply { message, answer });
                    return replies;
                }
                self.unanswered.push(message);
                if adding == Adding::ThenLost {
                    self.adding = Adding::Works;
                    self.loses_connection = true;
                }
                return replies;
            }
        };
        let is_answered = held.is_none();
        self.late.push(Late {
            name,
            keys,
            lands_after_ms,
            due_ms: None,
            message: held,
        });
        if is_answered {
            let answer = Answer::Done;
            replies.push(Reply { message, answer });
        }
        replies
    }

    fn take_away(&mut self, message: Message) -> Vec<Reply> {
        let body = message.body();
        let name = body.deserialize::<String>().expect("the published name");
        self.removed.push(Got {
            name: name.clone(),
            keys: Keys::new(),
            at: Instant::now(),
        });
        if let Removing::Error(error) = self.removing {
            let answer = Answer::Error(error);
            return vec![Reply { message, answer }];
        }
        let mut replies = if self.stacks {
            self.land(|post| post.name == name)
        } else {
            Vec::new()
        };
        for post in self.late.iter_mut().filter(|post| post.name == name) {
            let due_ms = post.lands_after_ms.map(|after_ms| self.now_ms + after_ms);
            post.due_ms = post.due_ms.or(due_ms);
        }
        self.remove(&name);
        if self.removing == Removing::Unanswered {
            self.unanswered.push(message);
        } else {
            let answer = Answer::Done;
            replies.push(Reply { message, answer });
        }
        replies
    }
}

/// The name and the keys of an `AddNotification`.
fn read_post(message: &Message) -> (String, Keys) {
    let body = message.body();
    let (name, keys) = body
        .deserialize::<(String, HashMap<String, Variant<'_>>)>()
        .expect("`AddNotification` has the published arguments");
    let printed = keys.iter().map(|(key, value)| {
        let value = format!("{} {value}", value.value_signature());
        (key.clone(), value)
    });
    (name, printed.collect())
}

struct Shared {
    desk: Mutex<Desk>,
    changed: Condvar,
    /// The half's, for a connection that is lost in a call.
    notices: Mutex<Option<Arc<Notices<SLOTS>>>>,
    /// Asks the bus who is on it.
    watcher: Peer,
}

impl Shared {
    /// Drops the calls that were not read of callers that left the bus. A portal asks the bus first
    /// who calls, and carries nothing out for one that is gone.
    fn drop_calls_of_the_gone(&self) {
        if lock(&self.desk).unread.is_empty() {
            return;
        }
        let watcher = &self.watcher;
        let on_bus = watcher.run(async {
            let bus = DBusProxy::new(watcher.connection()).await?;
            Ok(bus.list_names().await?)
        });
        lock(&self.desk).unread.retain(|message| {
            let header = message.header();
            let caller = header.sender().expect("the bus names it");
            on_bus.iter().any(|name| name.as_str() == caller.as_str())
        });
    }
}

/// The portal on a private bus. Dropped, it leaves the bus.
pub(super) struct FakePortal {
    shared: Arc<Shared>,
    pub(super) address: Address,
    service: Mutex<Option<PortalService>>,
}

impl FakePortal {
    /// One of version 2 that replaces a post.
    pub(super) fn serve(address: &Address) -> FakePortal {
        FakePortal::serve_as(address, 2, false)
    }

    pub(super) fn serve_as(address: &Address, version: u32, stacks: bool) -> FakePortal {
        let shared = Arc::new(Shared {
            desk: Mutex::new(Desk::new(version, stacks)),
            changed: Condvar::new(),
            notices: Mutex::default(),
            watcher: Peer::join_at(address),
        });
        let service = Mutex::new(Some(serve_desk(address, &shared)));
        FakePortal {
            shared,
            address: address.clone(),
            service,
        }
    }

    /// Leaves the bus, and what it did not carry out is lost. The screen stays.
    pub(super) fn leave(&self) {
        let service = lock(&self.service).take();
        drop(service);
        self.with(Desk::lose_calls);
    }

    /// Another program takes the portal's place and knows its screen.
    pub(super) fn come_back(&self) {
        let next = serve_desk(&self.address, &self.shared);
        let old = lock(&self.service).replace(next);
        self.with(Desk::lose_calls);
        drop(old);
    }

    /// The half's calls, which a lost connection needs.
    pub(super) fn know(&self, notices: &Arc<Notices<SLOTS>>) {
        *lock(&self.shared.notices) = Some(Arc::clone(notices));
    }

    pub(super) fn with<T>(&self, look: impl FnOnce(&mut Desk) -> T) -> T {
        look(&mut lock(&self.shared.desk))
    }

    /// Returns once it read every call that the bus passed on before this one: the bus keeps the
    /// order.
    pub(super) fn wait_for_calls_before(&self, peer: &Peer) {
        let body = (NOTIFICATION, "version");
        let interface = Some("org.freedesktop.DBus.Properties");
        peer.run(async {
            let connection = peer.connection();
            let to = Some(PORTAL);
            let call = connection.call_method(to, PORTAL_PATH, interface, "Get", &body);
            call.await
        });
    }

    /// Waits until `is_so`.
    pub(super) fn wait_until(&self, what: &str, is_so: impl Fn(&Desk) -> bool) {
        let desk = lock(&self.shared.desk);
        let waited = self
            .shared
            .changed
            .wait_timeout_while(desk, LONG, |desk| !is_so(desk));
        let (_desk, time) = waited.expect("the desk's lock");
        assert!(!time.timed_out(), "{what}");
    }

    /// Has it work from here on, and carries out and answers what waits. A post that was answered
    /// and is not on screen is late still.
    pub(super) fn settle(&self) {
        self.shared.drop_calls_of_the_gone();
        let replies = self.with(Desk::settle);
        self.send(replies);
    }

    /// Reads what it did not read, and answers it as `adding` and `removing` say.
    pub(super) fn thaw(&self) {
        self.shared.drop_calls_of_the_gone();
        let replies = self.with(|desk| {
            desk.is_frozen = false;
            let unread = std::mem::take(&mut desk.unread).into_iter();
            unread.flat_map(|message| desk.carry_out(message)).collect()
        });
        self.send(replies);
    }

    /// Has every post that is on its way land, with its number.
    pub(super) fn land_all(&self) {
        self.settle();
        let replies = self.with(|desk| {
            let replies = desk.land(|_| true);
            let now = Instant::now();
            for shown in &mut desk.shown {
                shown.numbered_at = now;
            }
            replies
        });
        self.send(replies);
    }

    /// `millis` of the test's time pass.
    pub(super) fn pass(&self, millis: u32) {
        let replies = self.with(|desk| {
            desk.now_ms += u64::from(millis);
            let now_ms = desk.now_ms;
            desk.land(|post| post.due_ms.is_some_and(|due_ms| due_ms <= now_ms))
        });
        self.send(replies);
    }

    fn send(&self, replies: Vec<Reply>) {
        self.shared.changed.notify_all();
        let service = lock(&self.service);
        let Some(service) = service.as_ref() else {
            return;
        };
        for reply in replies {
            bounded(send_reply(service.connection(), reply));
        }
    }

    /// The name and the title of each notification on screen, the oldest first.
    pub(super) fn screen(&self) -> Vec<(String, String)> {
        self.with(|desk| {
            let shown = desk.shown.iter();
            let title = |keys: &Keys| {
                let title = keys["title"].strip_prefix("s \"");
                let title = title.and_then(|title| title.strip_suffix('"'));
                title.expect("a text").to_owned()
            };
            shown
                .map(|shown| (shown.name.clone(), title(&shown.keys)))
                .collect()
        })
    }

    /// The titles on screen, the oldest first.
    pub(super) fn titles(&self) -> Vec<String> {
        let screen = self.screen().into_iter();
        screen.map(|(_, title)| title).collect()
    }
}

/// A portal's program over the screen of `shared`.
fn serve_desk(address: &Address, shared: &Arc<Shared>) -> PortalService {
    let served = Arc::clone(shared);
    PortalService::serve(address, async move |connection, message| {
        answer(&served, connection, message).await;
    })
}

async fn answer(shared: &Shared, connection: &Connection, message: Message) {
    let caller = {
        let header = message.header();
        assert_eq!(header.path().map(|path| path.as_str()), Some(PORTAL_PATH));
        header.sender().expect("the bus names it").to_string()
    };
    if lock(&shared.desk).calls_left == Some(1) {
        shared.drop_calls_of_the_gone();
    }
    let (replies, loses_connection) = {
        let mut desk = lock(&shared.desk);
        desk.callers.push(caller);
        let replies = desk.take(message);
        (replies, std::mem::take(&mut desk.loses_connection))
    };
    shared.changed.notify_all();
    for reply in replies {
        send_reply(connection, reply).await;
    }
    if loses_connection {
        let notices = lock(&shared.notices).clone();
        lose_connection(&notices.expect("the half's calls")).await;
    }
}

/// A caller that left the bus gets nothing.
async fn send_reply(connection: &Connection, reply: Reply) {
    let header = reply.message.header();
    let _ = match reply.answer {
        Answer::Done => connection.reply(&header, &()).await,
        Answer::Version(version) => connection.reply(&header, &Variant::from(version)).await,
        Answer::Error(name) => {
            let text = "a test's error";
            connection.reply_error(&header, name, &text).await
        }
    };
}
