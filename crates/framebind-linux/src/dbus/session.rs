//! The lock of the session on the bus (`super::locks` says who tells of it and what comes of it),
//! on Linux: the screen savers' signals on the session bus's connection, and `systemd-logind`'s on
//! a connection to the system bus, which has nothing else.
//!
//! Every signal is taken from the current owner of the sender's name only (`zbus`'s proxies), and
//! its body is decoded strictly: another one says nothing. What a program that owns such a name can
//! do is hide the app's text until the user's next input in the window, and end that.

use std::collections::HashMap;

use futures_lite::StreamExt;
use futures_lite::stream::Boxed;
use zbus::message::Message;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, Value};
use zbus::{Connection, Proxy};

use super::Client;
use super::locks::LockSource;
use super::portal::{CALL_BOUND_MS, PROPERTIES, SUBSCRIBE_BOUND_MS, bounded};

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";
const LOGIND_SESSION: &str = "org.freedesktop.login1.Session";
/// The caller's own session, or the user's graphical one for a program the user's `systemd`
/// started. Its signals come from the session's real path.
const OWN_SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const LOCKED_HINT: &str = "LockedHint";

/// A screen saver on the session bus: its name, which is also its interface's, and its path.
struct ScreenSaver {
    source: LockSource,
    name: &'static str,
    path: &'static str,
}

const SCREEN_SAVERS: [ScreenSaver; 2] = [
    ScreenSaver {
        source: LockSource::FreedesktopScreenSaver,
        name: "org.freedesktop.ScreenSaver",
        path: "/org/freedesktop/ScreenSaver",
    },
    ScreenSaver {
        source: LockSource::GnomeScreenSaver,
        name: "org.gnome.ScreenSaver",
        path: "/org/gnome/ScreenSaver",
    },
];

/// Follows the screen savers on `connection`, the session bus, until the bus goes. A name nobody
/// owns yet is followed too.
pub(super) async fn follow_screen_savers(connection: &Connection, client: &Client) {
    let mut signals: Boxed<(LockSource, Message)> = futures_lite::stream::empty().boxed();
    for saver in &SCREEN_SAVERS {
        let Some(proxy) = object(connection, saver.name, saver.path, saver.name).await else {
            continue;
        };
        let active = proxy.receive_signal("ActiveChanged");
        if let Some(active) = bounded(SUBSCRIBE_BOUND_MS, active).await {
            let source = saver.source;
            signals = signals
                .or(active.map(move |signal| (source, signal)))
                .boxed();
        }
    }
    while let Some((source, signal)) = signals.next().await {
        client.guarded(|| {
            let body = signal.body();
            if let Ok(active) = body.deserialize::<bool>() {
                client.session_locked(source, active);
            }
        });
    }
}

/// Follows the lock of the user's session on `connection`, the system bus, until the bus goes.
/// `None` when `logind` does not answer or knows no session for this process.
pub(super) async fn follow_logind(connection: &Connection, client: &Client) -> Option<()> {
    let path = session_path(connection).await?;
    let session = object(connection, LOGIND, path.clone(), LOGIND_SESSION).await?;
    let properties = object(connection, LOGIND, path, PROPERTIES).await?;
    let asks = bounded(SUBSCRIBE_BOUND_MS, session.receive_all_signals()).await?;
    let changes = properties.receive_signal_with_args("PropertiesChanged", &[(0, LOGIND_SESSION)]);
    let changes = bounded(SUBSCRIBE_BOUND_MS, changes).await?;
    let mut signals = asks.or(changes);
    while let Some(signal) = signals.next().await {
        client.guarded(|| {
            if let Some(locked) = session_signal(&signal) {
                client.session_locked(LockSource::Logind, locked);
            }
        });
    }
    Some(())
}

/// What a signal of the session says about its lock: `Lock`, `Unlock`, or a change of
/// `LockedHint`; `None` for any other.
fn session_signal(signal: &Message) -> Option<bool> {
    let header = signal.header();
    match header.member()?.as_str() {
        "Lock" => Some(true),
        "Unlock" => Some(false),
        "PropertiesChanged" => {
            let body = signal.body();
            let (interface, changed, _) = body
                .deserialize::<(&str, HashMap<&str, Value<'_>>, Vec<&str>)>()
                .ok()?;
            match changed.get(LOCKED_HINT) {
                Some(Value::Bool(locked)) if interface == LOGIND_SESSION => Some(*locked),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The path of this process's session, which its signals come from.
async fn session_path(connection: &Connection) -> Option<OwnedObjectPath> {
    let own = object(connection, LOGIND, OWN_SESSION_PATH, PROPERTIES).await?;
    let asked = (LOGIND_SESSION, "Id");
    let answer = bounded(CALL_BOUND_MS, own.call_method("Get", &asked)).await?;
    let body = answer.body();
    let Value::Str(id) = body.deserialize::<Value<'_>>().ok()? else {
        return None;
    };
    let manager = object(connection, LOGIND, LOGIND_PATH, LOGIND_MANAGER).await?;
    let asked = (id.as_str(),);
    let found = bounded(CALL_BOUND_MS, manager.call_method("GetSession", &asked)).await?;
    let body = found.body();
    body.deserialize::<OwnedObjectPath>().ok()
}

/// The interface `interface` of the object at `path` of the program `name`, with no property
/// cache. It sends nothing.
async fn object<P>(
    connection: &Connection,
    name: &'static str,
    path: P,
    interface: &'static str,
) -> Option<Proxy<'static>>
where
    P: TryInto<ObjectPath<'static>>,
    P::Error: Into<zbus::Error>,
{
    zbus::proxy::Builder::<Proxy<'static>>::new(connection)
        .destination(name)
        .ok()?
        .path(path)
        .ok()?
        .interface(interface)
        .ok()?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}
