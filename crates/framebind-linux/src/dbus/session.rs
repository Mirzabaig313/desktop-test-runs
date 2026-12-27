//! The lock of the session on the bus (`super::locks` says who tells of it and what comes of it),
//! on Linux: the screen savers' signals on the session bus's connection, and `systemd-logind`'s on
//! a connection to the system bus, which has nothing else.
//!
//! Every signal is taken from the current owner of the sender's name only (`zbus`'s proxies), and
//! its body is decoded strictly: another one says nothing. What a program that owns such a name can
//! do is hide the app's text until the user's next input in the window, and end that.

use std::cell::Cell;
use std::collections::HashMap;

use framebind_portal::{error_name, within};
use futures_lite::StreamExt;
use futures_lite::stream::Boxed;
use zbus::export::serde::Serialize;
use zbus::message::Message;
use zbus::proxy::{CacheProperties, MethodFlags};
use zbus::{Connection, DynamicType, ObjectPath, OwnedObjectPath, Proxy, Variant};

use super::Client;
use super::following::{Ended, Gap, beside};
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

/// Follows the screen savers on `connection`, the session bus, until it is lost. A name nobody owns
/// yet is followed too.
///
/// On a return each is asked, once, whether it is active: it may have told it in between. None is
/// started for that.
pub(super) async fn follow_screen_savers(
    connection: &Connection,
    client: &Client,
    is_return: bool,
) {
    let take = |(source, signal): (LockSource, Message)| {
        client.guarded(|| {
            if let Ok(active) = signal.body().deserialize::<bool>() {
                client.session_locked(source, active);
            }
        });
    };
    let mut signals: Boxed<(LockSource, Message)> = futures_lite::stream::empty().boxed();
    let mut savers = Vec::with_capacity(SCREEN_SAVERS.len());
    for saver in &SCREEN_SAVERS {
        let Some(proxy) = object(connection, saver.name, saver.path, saver.name).await else {
            continue;
        };
        let active = bounded(SUBSCRIBE_BOUND_MS, proxy.receive_signal("ActiveChanged"));
        let Some(active) = beside(&mut signals, take, active).await else {
            return;
        };
        let source = saver.source;
        signals = signals
            .or(active.map(move |signal| (source, signal)))
            .boxed();
        savers.push((source, proxy));
    }
    if is_return {
        for (source, saver) in &savers {
            let ask = saver.call_with_flags("GetActive", MethodFlags::NO_AUTO_START, &());
            let active = beside(&mut signals, take, bounded(CALL_BOUND_MS, ask)).await;
            if let Some(Some(active)) = active {
                client.session_locked(*source, active);
            }
        }
    }
    while let Some(signal) = signals.next().await {
        take(signal);
    }
}

/// Follows the lock of the user's session on `connection`, the system bus.
///
/// On a return the session's `LockedHint` is read once, since the lock may have been told in between.
/// A hint that says "not locked" ends only a lock that the hint itself had told: a locker that does
/// not set it, started by an ask (`swaylock`), can still be there. Then the app stays masked until
/// the next word, or the user's input. `is_hinted` keeps that from one connection to the next.
pub(super) async fn follow_logind(
    connection: &Connection,
    client: &Client,
    gap: &Gap<'_>,
    is_return: bool,
    is_hinted: &Cell<bool>,
) -> Ended {
    match logind_ended(connection, client, gap, is_return, is_hinted).await {
        Ok(()) => Ended::Lost,
        Err(ended) => ended,
    }
}

async fn logind_ended(
    connection: &Connection,
    client: &Client,
    gap: &Gap<'_>,
    is_return: bool,
    is_hinted: &Cell<bool>,
) -> Result<(), Ended> {
    let path = session_path(connection).await?;
    let session = logind_object(connection, path.clone(), LOGIND_SESSION).await?;
    let properties = logind_object(connection, path, PROPERTIES).await?;
    let say = |(locked, by_hint): (bool, bool)| {
        is_hinted.set(locked && by_hint);
        client.session_locked(LockSource::Logind, locked);
        gap.knows();
    };
    let take = |signal: Message| {
        client.guarded(|| {
            if let Some(word) = session_signal(&signal) {
                say(word);
            }
        });
    };
    let asks = bounded(SUBSCRIBE_BOUND_MS, session.receive_all_signals()).await;
    let mut asks = asks.ok_or(Ended::Lost)?;
    let changes = properties.receive_signal_with_args("PropertiesChanged", &[(0, LOGIND_SESSION)]);
    let changes = bounded(SUBSCRIBE_BOUND_MS, changes);
    let changes = beside(&mut asks, take, changes).await.ok_or(Ended::Lost)?;
    let mut signals = asks.or(changes);
    gap.follows();
    if is_return {
        let hint = ask(&properties, "Get", &(LOGIND_SESSION, LOCKED_HINT));
        match beside(&mut signals, take, hint).await {
            Ok(answer) => {
                let hint = answer.body();
                match hint.deserialize::<Variant<'_>>() {
                    Ok(Variant::Bool(true)) => say((true, true)),
                    Ok(Variant::Bool(false)) if is_hinted.get() => say((false, true)),
                    Ok(Variant::Bool(false)) => gap.knows(),
                    _ => {}
                }
            }
            Err(Ended::Lost) => return Err(Ended::Lost),
            // One that has no such property.
            Err(Ended::Absent) => {}
        }
    }
    while let Some(signal) = signals.next().await {
        take(signal);
    }
    Ok(())
}

/// What a signal of the session says about its lock, and whether the hint said it: `Lock`, `Unlock`,
/// or a change of `LockedHint`; `None` for any other.
fn session_signal(signal: &Message) -> Option<(bool, bool)> {
    let header = signal.header();
    match header.member()?.as_str() {
        "Lock" => Some((true, false)),
        "Unlock" => Some((false, false)),
        "PropertiesChanged" => {
            let body = signal.body();
            let (interface, changed, _) = body
                .deserialize::<(&str, HashMap<&str, Variant<'_>>, Vec<&str>)>()
                .ok()?;
            match changed.get(LOCKED_HINT) {
                Some(Variant::Bool(locked)) if interface == LOGIND_SESSION => Some((*locked, true)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The path of this process's session, which its signals come from.
async fn session_path(connection: &Connection) -> Result<OwnedObjectPath, Ended> {
    let own = logind_object(connection, OWN_SESSION_PATH, PROPERTIES).await?;
    let answer = ask(&own, "Get", &(LOGIND_SESSION, "Id")).await?;
    let body = answer.body();
    let Ok(Variant::Str(id)) = body.deserialize::<Variant<'_>>() else {
        return Err(Ended::Absent);
    };
    let manager = logind_object(connection, LOGIND_PATH, LOGIND_MANAGER).await?;
    let found = ask(&manager, "GetSession", &(id.as_str(),)).await?;
    let path = found.body().deserialize::<OwnedObjectPath>();
    path.map_err(|_| Ended::Absent)
}

/// How the errors start that say that there is no `logind`, or none that knows what it is asked for.
const ABSENT: [&str; 7] = [
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.AccessDenied",
    "org.freedesktop.DBus.Error.Unknown",
    "org.freedesktop.DBus.Error.InvalidArgs",
    "org.freedesktop.DBus.Error.Failed",
    "org.freedesktop.login1.",
];

/// `logind`'s answer to `method`. Every error but those of [`ABSENT`] can pass.
async fn ask<B>(object: &Proxy<'_>, method: &'static str, body: &B) -> Result<Message, Ended>
where
    B: Serialize + DynamicType,
{
    match within(CALL_BOUND_MS, Box::pin(object.call_method(method, body))).await {
        Some(Ok(answer)) => Ok(answer),
        Some(Err(error)) => {
            let name = error_name(&error);
            let is_absent = |name: &str| ABSENT.iter().any(|start| name.starts_with(start));
            Err(if name.as_deref().is_some_and(is_absent) {
                Ended::Absent
            } else {
                Ended::Lost
            })
        }
        None => Err(Ended::Lost),
    }
}

async fn logind_object<P>(
    connection: &Connection,
    path: P,
    interface: &'static str,
) -> Result<Proxy<'static>, Ended>
where
    P: TryInto<ObjectPath<'static>>,
    P::Error: Into<zbus::Error>,
{
    let object = object(connection, LOGIND, path, interface).await;
    object.ok_or(Ended::Absent)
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
        .path(path)
        .interface(interface)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}
