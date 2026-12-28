//! The portal the test serves on a private bus, with the screen of the desktop behind it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use framebind_portal::Connection;
use framebind_portal::PORTAL_PATH;
use zbus::Address;
use zbus::Variant;
use zbus::message::Message;

use super::fixture::{LONG, PortalService, bounded, lock};

/// The portal's interface for notifications.
const NOTIFICATION: &str = "org.freedesktop.portal.Notification";

/// What the portal does with a call.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Serving {
    /// Carries it out and answers.
    AtOnce,
    /// Answers, and carries it out when the test says so: a call after it overtakes it.
    Overtaken,
    /// Neither, until the test says so.
    Held,
    /// Carries it out, and answers nothing.
    Unanswered,
    /// Answers the error of this name.
    Error(&'static str),
}

/// The keys of a notification, each value as `zvariant` writes it.
pub(super) type Notification = BTreeMap<String, String>;

/// A notification on screen.
#[derive(Clone)]
pub(super) struct Shown {
    /// `None` once the portal forgot it: no removal reaches it.
    name: Option<String>,
    pub(super) keys: Notification,
    posted_at: Instant,
}

/// An `AddNotification` that is not carried out.
struct HeldPost {
    /// Set when it has no answer.
    message: Option<Message>,
    id: String,
    notification: Notification,
}

/// The portal, and what the user sees.
pub(super) struct Desk {
    pub(super) adding: Serving,
    pub(super) removing: Serving,
    pub(super) version: u32,
    /// Every post is a new notification, as the KDE portal makes it, and its name is the newest's
    /// alone.
    pub(super) stacks: bool,
    /// How long after a post the notification server's answer reaches the portal. The GTK and the
    /// KDE portal have no number to close it by before, and a removal then forgets the name and
    /// closes nothing.
    pub(super) number_after: Duration,
    held: Vec<HeldPost>,
    /// On screen, the oldest first.
    pub(super) shown: Vec<Shown>,
    /// Every `AddNotification` it got.
    pub(super) added: Vec<(String, Notification)>,
    /// Every `RemoveNotification` it got.
    pub(super) removed: Vec<String>,
    /// The caller of each of both.
    pub(super) callers: Vec<String>,
    /// The callers that registered as the app.
    pub(super) known: Vec<String>,
    /// How many calls came from another caller.
    pub(super) strangers: usize,
    held_removals: Vec<Message>,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            adding: Serving::AtOnce,
            removing: Serving::AtOnce,
            version: 2,
            stacks: false,
            number_after: Duration::ZERO,
            held: Vec::new(),
            shown: Vec::new(),
            added: Vec::new(),
            removed: Vec::new(),
            callers: Vec::new(),
            known: Vec::new(),
            strangers: 0,
            held_removals: Vec::new(),
        }
    }

    fn post(&mut self, id: String, keys: Notification) {
        let named = self.shown.iter_mut();
        let known = named
            .into_iter()
            .find(|shown| shown.name.as_ref() == Some(&id));
        match known {
            Some(known) if !self.stacks => {
                known.keys = keys;
                return;
            }
            Some(older) => older.name = None,
            None => {}
        }
        self.shown.push(Shown {
            name: Some(id),
            keys,
            posted_at: Instant::now(),
        });
    }

    fn remove(&mut self, id: &str) {
        let named = |shown: &Shown| shown.name.as_deref() == Some(id);
        let Some(at) = self.shown.iter().position(named) else {
            return;
        };
        if self.shown[at].posted_at.elapsed() < self.number_after {
            self.shown[at].name = None;
        } else {
            self.shown.remove(at);
        }
    }

    /// The error for a call, `None` for an answer, and whether there is one at all.
    fn add(&mut self, message: &Message) -> Option<Result<(), &'static str>> {
        let body = message.body();
        let (id, notification) = body
            .deserialize::<(String, HashMap<String, Variant<'_>>)>()
            .expect("`AddNotification` has the published arguments");
        let printed = notification.iter();
        let notification: Notification = printed
            .map(|(key, value)| (key.clone(), value.to_string()))
            .collect();
        self.added.push((id.clone(), notification.clone()));
        if self.version < 2 && notification.contains_key("display-hint") {
            return Some(Err("org.freedesktop.portal.Error.InvalidArgument"));
        }
        let held = |message| HeldPost {
            message,
            id: id.clone(),
            notification: notification.clone(),
        };
        match self.adding {
            Serving::AtOnce => self.post(id, notification),
            Serving::Overtaken => {
                let post = held(None);
                self.held.push(post);
            }
            Serving::Held => {
                let post = held(Some(message.clone()));
                self.held.push(post);
                return None;
            }
            Serving::Unanswered => {
                self.post(id, notification);
                return None;
            }
            Serving::Error(name) => return Some(Err(name)),
        }
        Some(Ok(()))
    }

    fn take_away(&mut self, message: &Message) -> Option<Result<(), &'static str>> {
        let body = message.body();
        let id = body.deserialize::<String>().expect("the published name");
        self.removed.push(id.clone());
        match self.removing {
            Serving::Held => {
                self.held_removals.push(message.clone());
                return None;
            }
            Serving::Error(name) => return Some(Err(name)),
            _ => self.remove(&id),
        }
        Some(Ok(()))
    }
}

struct Shared {
    desk: Mutex<Desk>,
    changed: Condvar,
}

/// The portal on a private bus. Dropped, it leaves the bus, and the screen stays as it is.
pub(super) struct FakePortal {
    shared: Arc<Shared>,
    service: PortalService,
}

impl FakePortal {
    pub(super) fn serve(address: &Address) -> FakePortal {
        FakePortal::serve_on(address, Desk::new())
    }

    fn serve_on(address: &Address, desk: Desk) -> FakePortal {
        let shared = Arc::new(Shared {
            desk: Mutex::new(desk),
            changed: Condvar::new(),
        });
        let served = Arc::clone(&shared);
        FakePortal {
            shared,
            service: PortalService::serve(address, async move |connection, message| {
                answer(&served, connection, &message).await;
            }),
        }
    }

    /// Leaves the bus. The screen it leaves is what a portal that comes back finds.
    pub(super) fn leave(self) -> Vec<Shown> {
        self.with(|desk| std::mem::take(&mut desk.shown))
    }

    /// The portal that comes back to a screen.
    pub(super) fn serve_again(address: &Address, shown: Vec<Shown>) -> FakePortal {
        let desk = Desk {
            shown,
            ..Desk::new()
        };
        FakePortal::serve_on(address, desk)
    }

    pub(super) fn with<T>(&self, look: impl FnOnce(&mut Desk) -> T) -> T {
        look(&mut lock(&self.shared.desk))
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

    /// Carries out what is held, and answers what has no answer.
    pub(super) fn land(&self) {
        let held = self.with(|desk| {
            let held = std::mem::take(&mut desk.held);
            let mut messages = Vec::new();
            for post in held {
                desk.post(post.id, post.notification);
                messages.extend(post.message);
            }
            messages
        });
        self.shared.changed.notify_all();
        for message in held {
            // A caller that left the bus gets nothing.
            let _ = bounded(self.service.connection().reply(&message.header(), &()));
        }
    }

    /// Answers the removals that are held.
    pub(super) fn answer_removals(&self) {
        for message in self.with(|desk| std::mem::take(&mut desk.held_removals)) {
            let _ = bounded(self.service.connection().reply(&message.header(), &()));
        }
    }

    /// The titles on screen, the oldest first.
    pub(super) fn titles(&self) -> Vec<String> {
        self.with(|desk| {
            let shown = desk.shown.iter();
            shown.map(|shown| shown.keys["title"].clone()).collect()
        })
    }
}

async fn answer(shared: &Shared, connection: &Connection, message: &Message) {
    let header = message.header();
    let interface = header.interface().map(ToString::to_string);
    let member = header.member().map(ToString::to_string);
    let call = (interface.as_deref(), member.as_deref());
    if call == (Some("org.freedesktop.DBus.Properties"), Some("Get")) {
        let version = lock(&shared.desk).version;
        let _ = connection.reply(&header, &Variant::from(version)).await;
        return;
    }
    if call
        == (
            Some("org.freedesktop.host.portal.Registry"),
            Some("Register"),
        )
    {
        let caller = header.sender().expect("the bus names it").to_string();
        lock(&shared.desk).known.push(caller);
        let _ = connection.reply(&header, &()).await;
        return;
    }
    assert_eq!(call.0, Some(NOTIFICATION));
    assert_eq!(header.path().map(|path| path.as_str()), Some(PORTAL_PATH));
    let answer = {
        let mut desk = lock(&shared.desk);
        let caller = header.sender().expect("the bus names it").to_string();
        desk.strangers += usize::from(!desk.known.contains(&caller));
        desk.callers.push(caller);
        match call.1 {
            Some("AddNotification") => desk.add(message),
            Some("RemoveNotification") => desk.take_away(message),
            other => panic!("no method of the portal's: {other:?}"),
        }
    };
    shared.changed.notify_all();
    let _ = match answer {
        None => return,
        Some(Ok(())) => connection.reply(&header, &()).await,
        Some(Err(name)) => {
            connection
                .reply_error(&header, name, &"a test's error")
                .await
        }
    };
}
