//! The portal that a test serves on a private bus.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use framebind_portal::Connection;
use framebind_portal::PORTAL_PATH;
use zbus::Variant;
use zbus::message::Message;

use super::super::NETWORK_MONITOR;
use super::fixture::{LONG, Peer, PortalService, TestBus, bounded, lock};

/// The started program only makes the file that [`has_started_portal`] looks for.
pub(super) fn bus_that_starts_a_portal() -> TestBus {
    TestBus::that_starts(|folder| format!("/usr/bin/touch {}/started", folder.display()))
}

pub(super) fn has_started_portal(bus: &TestBus) -> bool {
    bus.folder.0.join("started").exists()
}

/// Sends `changed` as if `peer` were the portal, and returns once the bus took it.
pub(super) fn signal_change_as(peer: &Peer) {
    let connection = peer.connection();
    peer.run(connection.emit_signal(None::<&str>, PORTAL_PATH, NETWORK_MONITOR, "changed", &()));
    peer.wait_for_bus();
}

#[derive(Clone)]
pub(super) enum Answer {
    Status(Vec<(&'static str, Variant<'static>)>),
    Bool(bool),
    U32(u32),
    Text(&'static str),
    Empty,
    Error(&'static str),
    Silent,
    /// No answer until [`FakePortal::answer_held`].
    Held,
}

pub(super) fn full_status(available: bool, metered: bool, connectivity: u32) -> Answer {
    Answer::Status(vec![
        ("available", Variant::Bool(available)),
        ("metered", Variant::Bool(metered)),
        ("connectivity", Variant::U32(connectivity)),
    ])
}

type Script = Arc<Mutex<HashMap<&'static str, Answer>>>;
type HeldCalls = Arc<Mutex<Vec<Message>>>;

pub(super) struct Call {
    pub(super) method: String,
    pub(super) caller: String,
}

pub(super) struct FakePortal {
    script: Script,
    calls: Receiver<Call>,
    held: HeldCalls,
    service: PortalService,
}

impl FakePortal {
    /// Answers `GetStatus` with `status`, and later every method the test scripts. Any other is
    /// unknown.
    pub(super) fn serve(bus: &TestBus, status: Answer) -> FakePortal {
        let script: Script = Arc::new(Mutex::new(HashMap::from([("GetStatus", status)])));
        let (calls_to, calls) = mpsc::channel();
        let held = HeldCalls::default();
        let desk = Desk {
            script: Arc::clone(&script),
            calls: calls_to,
            held: Arc::clone(&held),
        };
        FakePortal {
            script,
            calls,
            held,
            service: PortalService::serve(&bus.address, async move |connection, message| {
                take_call(connection, message, &desk).await;
            }),
        }
    }

    pub(super) fn name(&self) -> String {
        self.service.name()
    }

    pub(super) fn answer(&self, method: &'static str, answer: Answer) {
        lock(&self.script).insert(method, answer);
    }

    /// Answers no `GetStatus`, as a portal of the interface's version 2.
    pub(super) fn only_version_2(&self, available: Answer, metered: Answer, connectivity: Answer) {
        let mut script = lock(&self.script);
        script.clear();
        script.insert("GetAvailable", available);
        script.insert("GetMetered", metered);
        script.insert("GetConnectivity", connectivity);
    }

    pub(super) fn wait_call(&self) -> Call {
        self.calls.recv_timeout(LONG).expect("the portal is called")
    }

    /// Whether no call comes for a time long enough for one.
    pub(super) fn is_left_alone(&self) -> bool {
        self.calls.recv_timeout(Duration::from_millis(500)).is_err()
    }

    /// The calls so far that no wait took.
    pub(super) fn calls(&self) -> Vec<Call> {
        self.calls.try_iter().collect()
    }

    pub(super) fn answer_held(&self, answer: Answer) {
        let held = std::mem::take(&mut *lock(&self.held));
        assert!(!held.is_empty(), "a call is held");
        bounded(async {
            for message in &held {
                send(self.service.connection(), message, answer.clone()).await;
            }
        });
    }

    pub(super) fn signal_changes(&self, count: usize) {
        bounded(async {
            for _ in 0..count {
                self.service
                    .connection()
                    .emit_signal(None::<&str>, PORTAL_PATH, NETWORK_MONITOR, "changed", &())
                    .await
                    .expect("the signal is sent");
            }
        });
    }
}

struct Desk {
    script: Script,
    calls: Sender<Call>,
    held: HeldCalls,
}

async fn take_call(connection: &Connection, message: Message, desk: &Desk) {
    let header = message.header();
    let method = header
        .member()
        .expect("a call names its method")
        .to_string();
    let caller = header.sender().expect("the bus names it").to_string();
    let answer = lock(&desk.script).get(method.as_str()).cloned();
    let answer = answer.unwrap_or(Answer::Error("org.freedesktop.DBus.Error.UnknownMethod"));
    if matches!(answer, Answer::Held) {
        lock(&desk.held).push(message.clone());
    }
    let _ = desk.calls.send(Call { method, caller });
    send(connection, &message, answer).await;
}

async fn send(connection: &Connection, message: &Message, answer: Answer) {
    let header = message.header();
    let sent = match answer {
        Answer::Status(status) => {
            let status: HashMap<&str, Variant<'_>> = status.into_iter().collect();
            connection.reply(&header, &status).await
        }
        Answer::Bool(value) => connection.reply(&header, &value).await,
        Answer::U32(value) => connection.reply(&header, &value).await,
        Answer::Text(value) => connection.reply(&header, &value).await,
        Answer::Empty => connection.reply(&header, &()).await,
        Answer::Error(name) => {
            connection
                .reply_error(&header, name, &"a test's error")
                .await
        }
        Answer::Silent | Answer::Held => Ok(()),
    };
    // A caller that left the bus gets nothing.
    let _ = sent;
}
