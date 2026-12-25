//! The portal the test serves on a private bus, with the screen of the desktop behind it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex};

use framebind_portal::PORTAL_PATH;
use zbus::message::Message;
use zbus::zvariant::Value;
use zbus::{Address, Connection};

use super::super::NOTIFICATION;
use super::fixture::{LONG, PortalService, bounded, lock};

/// What the portal does with a call.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Serving {
    /// Carries it out and answers.
    AtOnce,
    /// Answers, and carries it out when the test says so: a call after it overtakes it.
    Overtaken,
    /// Neither, until the test says so.
    Held,
    /// Answers the error of this name.
    Error(&'static str),
}

/// The keys of a notification, each value as `zvariant` writes it.
pub(super) type Notification = BTreeMap<String, String>;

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
    /// A post beside an earlier one of its name, as the KDE portal makes it: a removal takes the
    /// newest away.
    pub(super) stacks: bool,
    held: Vec<HeldPost>,
    /// On screen, the oldest first.
    pub(super) shown: Vec<(String, Notification)>,
    /// Every `AddNotification` it got.
    pub(super) added: Vec<(String, Notification)>,
    /// Every `RemoveNotification` it got.
    pub(super) removed: Vec<String>,
    /// The caller of each of both.
    pub(super) callers: Vec<String>,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            adding: Serving::AtOnce,
            removing: Serving::AtOnce,
            version: 2,
            stacks: false,
            held: Vec::new(),
            shown: Vec::new(),
            added: Vec::new(),
            removed: Vec::new(),
            callers: Vec::new(),
        }
    }

    fn post(&mut self, id: String, notification: Notification) {
        if !self.stacks {
            self.shown.retain(|(shown, _)| *shown != id);
        }
        self.shown.push((id, notification));
    }

    fn remove(&mut self, id: &str) {
        if let Some(at) = self.shown.iter().rposition(|(shown, _)| shown == id) {
            self.shown.remove(at);
        }
    }

    /// The error for a call, `None` for an answer, and whether there is one at all.
    fn add(&mut self, message: &Message) -> Option<Result<(), &'static str>> {
        let body = message.body();
        let (id, notification) = body
            .deserialize::<(String, HashMap<String, Value<'_>>)>()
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
            Serving::Error(name) => return Some(Err(name)),
        }
        Some(Ok(()))
    }

    fn take_away(&mut self, message: &Message) -> Option<Result<(), &'static str>> {
        let body = message.body();
        let id = body.deserialize::<String>().expect("the published name");
        self.removed.push(id.clone());
        match self.removing {
            Serving::Held => return None,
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
    pub(super) fn leave(self) -> Vec<(String, Notification)> {
        self.with(|desk| std::mem::take(&mut desk.shown))
    }

    /// The portal that comes back to a screen.
    pub(super) fn serve_again(address: &Address, shown: Vec<(String, Notification)>) -> FakePortal {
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

    /// The names it was asked to add, and what is on screen.
    pub(super) fn titles(&self) -> Vec<String> {
        self.with(|desk| {
            let shown = desk.shown.iter();
            shown.map(|(_, keys)| keys["title"].clone()).collect()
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
        let _ = connection.reply(&header, &Value::from(version)).await;
        return;
    }
    assert_eq!(call.0, Some(NOTIFICATION));
    assert_eq!(header.path().map(|path| path.as_str()), Some(PORTAL_PATH));
    let answer = {
        let mut desk = lock(&shared.desk);
        let caller = header.sender().expect("the bus names it").to_string();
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
