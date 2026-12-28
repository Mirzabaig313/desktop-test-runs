//! Listens for the session's lock: the screen savers on the session bus and `systemd-logind` on the
//! system bus.
//!
//! `zbus` accepts signals only from the owner of the name, and a body of another type is ignored.
//! The worst a program with such a name can do is mask the app until the user's next input.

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
/// The caller's own session, or the user's graphical one for a program started by the user's
/// `systemd`. Signals come from the session's real path instead.
const OWN_SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const LOCKED_HINT: &str = "LockedHint";

/// `name` is the bus name and also the interface.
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

/// Follows the screen savers until the connection is lost, those included that start later.
///
/// After a reconnect each is asked once whether it is active, without starting it.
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

/// Follows the user's session until the connection is lost.
///
/// After a reconnect `LockedHint` is read once. "Not locked" then ends only a lock that the hint
/// itself reported, because a locker such as `swaylock` does not set it. `is_hinted` remembers that
/// across connections.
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
            // This `logind` has no such property.
            Err(Ended::Absent) => {}
        }
    }
    while let Some(signal) = signals.next().await {
        take(signal);
    }
    Ok(())
}

/// Whether the signal says locked, and whether that came from `LockedHint`.
pub(super) fn session_signal(signal: &Message) -> Option<(bool, bool)> {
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

/// Prefixes of the errors that mean there is no `logind`, or none that knows the session.
const ABSENT: [&str; 7] = [
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.AccessDenied",
    "org.freedesktop.DBus.Error.Unknown",
    "org.freedesktop.DBus.Error.InvalidArgs",
    "org.freedesktop.DBus.Error.Failed",
    "org.freedesktop.login1.",
];

/// Calls `method`. Errors other than those in [`ABSENT`] count as a lost connection.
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

/// A proxy without a property cache. Building it sends nothing.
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
