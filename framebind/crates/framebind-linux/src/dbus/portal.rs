//! The `framebind-dbus` thread's body on Linux: the session bus, the settings portal's `ReadAll`
//! and `SettingChanged`, the power profile portal's property and the screen savers' signals, and
//! the system bus for `systemd-logind`'s (`super::session`), through `zbus` on an executor
//! this thread drives. The connection is `framebind-portal`'s, as the plugins' halves' are: made to
//! a Unix socket only, run by this thread alone, told the app's id before anything else, and ended
//! so that nothing of it stays.
//!
//! Every wait but the connection's end races the host's stop ([`Stop::fired`]), so the close ends
//! the thread wherever it waits; the end has a bound of its own. The connection has one too,
//! the app's id included (`super::following`), and each call [`CALL_BOUND_MS`], so a portal that
//! answers one of the two reads and not the other still gives that one.
//!
//! One thread beside this one serves the connections: `async-io`'s reactor thread (`async-io`, one
//! per process, made on first use and never ended; at rest it blocks in the reactor).
//!
//! The signal streams are `zbus` proxies' streams, which take a signal only from the portal's
//! current owner, so another peer on the bus cannot send a setting. A proxy's stream has no
//! setting for its queue: each holds at most `zbus`'s 64 messages, and at the bound the
//! connection's reader waits until this thread reads the stream. So each stream is read from the
//! moment it is there, also while this thread waits for an answer ([`beside`]). `zbus` itself waits
//! for one with a queue of its own unread as it makes a stream: who fills that one ends the
//! subscription's bound, and the connection is made anew.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::Instant;

use framebind_portal::{Bus, Connection, PORTAL_PATH, block_on, portal_object, within};
use futures_lite::{FutureExt, StreamExt, future};
use zbus::message::Message;
use zbus::{Proxy, Variant};

use super::following::{Ended, Gap, Pauses, beside, pause, stay_on_bus};
use super::session::{follow_logind, follow_screen_savers};
use super::settings::{
    MAX_BUTTON_LAYOUT_BYTES, MAX_VARIANT_LAYERS, PORTAL_KEYS, PORTAL_NAMESPACES,
    POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED, PortalValue,
};
use super::{Client, NO_LOGIND_LINE, SESSION_BUS_LINE, SYSTEM_BUS_LINE, Stop};

const SETTINGS: &str = "org.freedesktop.portal.Settings";
pub(super) const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The longest one method call waits for its answer, in milliseconds: the first read may start the
/// portal.
pub(super) const CALL_BOUND_MS: u32 = 2_000;
/// The longest one subscription takes: it is three calls of the bus itself (two match rules and the
/// name's owner).
pub(super) const SUBSCRIBE_BOUND_MS: u32 = 3 * CALL_BOUND_MS;

/// The thread's body: follows the settings and the session's lock on the session bus and the
/// system bus until the stop fires.
pub(super) fn serve(client: &Client, stop: &Stop) {
    let pauses = Pauses::OF_THE_HOST;
    block_on(future::zip(
        Box::pin(serve_session_bus(&Bus::Session, client, stop, pauses)),
        Box::pin(serve_system_bus(&Bus::System, client, stop, pauses)),
    ));
}

/// The size of the two halves, each in bytes.
#[cfg(test)]
pub(super) fn sizes(client: &Client, stop: &Stop) -> [usize; 2] {
    let pauses = Pauses::OF_THE_HOST;
    [
        size_of_val(&serve_session_bus(&Bus::Session, client, stop, pauses)),
        size_of_val(&serve_system_bus(&Bus::System, client, stop, pauses)),
    ]
}

/// The session bus's half of [`serve`] alone, on `bus`.
#[cfg(test)]
pub(super) fn serve_at(bus: &Bus, client: &Client, stop: &Stop, pauses: Pauses) {
    block_on(serve_session_bus(bus, client, stop, pauses));
}

/// The system bus's half of [`serve`] alone, on `bus`.
#[cfg(test)]
pub(super) fn serve_system_at(bus: &Bus, client: &Client, stop: &Stop, pauses: Pauses) {
    block_on(serve_system_bus(bus, client, stop, pauses));
}

/// Follows the settings portal and the screen savers on `bus`. Without the portal, the savers
/// alone, until one comes.
async fn serve_session_bus(bus: &Bus, client: &Client, stop: &Stop, pauses: Pauses) {
    let lost = |has_none| {
        if has_none {
            client.unavailable();
        }
        client.log_once(SESSION_BUS_LINE);
    };
    let settings_and_savers = async |connection: &Connection, is_return| {
        let settings = follow_settings(connection, client, pauses);
        settings
            .or(follow_screen_savers(connection, client, is_return))
            .await;
        Ended::Lost
    };
    stay_on_bus(bus, stop, pauses, lost, settings_and_savers).await;
}

/// Follows `systemd-logind` on `bus`. Without it, or in a sandbox that hides it, nothing.
async fn serve_system_bus(bus: &Bus, client: &Client, stop: &Stop, pauses: Pauses) {
    let is_hinted = Cell::new(false);
    let gap = Gap::new(client, pauses);
    let lost = |_| {
        client.log_once(SYSTEM_BUS_LINE);
        gap.lost();
    };
    let logind = async |connection: &Connection, is_return| {
        let ended = follow_logind(connection, client, &gap, is_return, &is_hinted).await;
        if ended == Ended::Absent {
            client.log_once(NO_LOGIND_LINE);
        }
        ended
    };
    let stay = stay_on_bus(bus, stop, pauses, lost, logind);
    stay.or(gap.watch()).await;
}

/// What a change on the bus is about.
enum Event {
    Setting(Message),
    PowerProfile(Message),
}

/// `call`'s value, `None` for an error or for none within `bound_ms` milliseconds.
pub(super) fn bounded<T>(
    bound_ms: u32,
    call: impl Future<Output = zbus::Result<T>>,
) -> impl Future<Output = Option<T>> {
    let call = Box::pin(call);
    async move { within(bound_ms, call).await?.ok() }
}

/// What the portal said to a read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answered {
    Yes,
    /// The bus or the portal answered with errors alone.
    Absent,
    /// Nothing came in time.
    Silent,
}

/// Follows the settings on `connection` until it is lost. A portal that is not there is waited for,
/// and one that does not answer is asked again after a pause.
async fn follow_settings(connection: &Connection, client: &Client, mut pauses: Pauses) {
    loop {
        let begun = Instant::now();
        match follow_portal(connection, client).await {
            Answered::Yes => return,
            Answered::Absent => {
                client.unavailable();
                if wait_for_portal(connection).await.is_none() {
                    return;
                }
            }
            Answered::Silent => client.unavailable(),
        }
        pause(pauses.after(begun.elapsed())).await;
    }
}

/// Ready once a program takes the portal's name; `None` when the connection is lost.
async fn wait_for_portal(connection: &Connection) -> Option<()> {
    let portal = portal_object(connection, PORTAL_PATH, SETTINGS).await?;
    let mut owners = bounded(SUBSCRIBE_BOUND_MS, portal.receive_owner_changed()).await?;
    while owners.next().await?.is_none() {}
    Some(())
}

/// Reads every key, subscribes to the changes and reads again, then follows the changes until
/// the connection is lost, which is [`Answered::Yes`]; else why the first read gave nothing.
async fn follow_portal(connection: &Connection, client: &Client) -> Answered {
    let settings = portal_object(connection, PORTAL_PATH, SETTINGS).await;
    let properties = portal_object(connection, PORTAL_PATH, PROPERTIES).await;
    let (Some(settings), Some(properties)) = (settings, properties) else {
        return Answered::Absent;
    };
    // The first read comes before the subscriptions, so the UI thread's wait for it holds as
    // few round trips as it can; the read after them gives a change made in between.
    let answered = read_all(&settings, &properties, client).await;
    if answered != Answered::Yes {
        return answered;
    }
    client.first_read_done();
    follow_changes(&settings, &properties, client).await;
    Answered::Yes
}

/// `None` when the connection is lost, as at the end of the changes.
async fn follow_changes(
    settings: &Proxy<'_>,
    properties: &Proxy<'_>,
    client: &Client,
) -> Option<()> {
    let take = |event| match event {
        Event::Setting(message) => setting_changed(&message, client),
        Event::PowerProfile(message) => power_profile_changed(&message, client),
    };
    let changed = settings.receive_signal("SettingChanged");
    let changed = bounded(SUBSCRIBE_BOUND_MS, changed).await?;
    let mut changed = changed.map(Event::Setting);
    let power =
        properties.receive_signal_with_args("PropertiesChanged", &[(0, POWER_PROFILE_MONITOR)]);
    let power = beside(&mut changed, take, bounded(SUBSCRIBE_BOUND_MS, power)).await?;
    let mut events = changed.or(power.map(Event::PowerProfile));
    beside(&mut events, take, read_all(settings, properties, client)).await;
    while let Some(event) = events.next().await {
        take(event);
    }
    None
}

/// Reads every key, with one `ReadAll` of [`PORTAL_NAMESPACES`], and the power-saver property,
/// the two calls at once, into `client`. One answer of the two is a yes.
async fn read_all(settings: &Proxy<'_>, properties: &Proxy<'_>, client: &Client) -> Answered {
    let namespaces = PORTAL_NAMESPACES.as_slice();
    let power = (POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED);
    let (all, power) = future::zip(
        within(
            CALL_BOUND_MS,
            Box::pin(settings.call_method("ReadAll", &(namespaces,))),
        ),
        within(
            CALL_BOUND_MS,
            Box::pin(properties.call_method("Get", &power)),
        ),
    )
    .await;
    if let Some(Ok(reply)) = &all {
        client.guarded(|| read_all_reply(reply, client));
    }
    if let Some(Ok(reply)) = &power {
        client.guarded(|| read_reply(reply, POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED, client));
    }
    match (all, power) {
        (Some(Ok(_)), _) | (_, Some(Ok(_))) => Answered::Yes,
        (Some(Err(_)), Some(Err(_))) => Answered::Absent,
        _ => Answered::Silent,
    }
}

/// A `ReadAll` answer, `a{sa{sv}}`: each of the [`PORTAL_KEYS`] it holds handed to `client`, in
/// their order; the other keys are not looked at, and a body of another signature gives nothing.
fn read_all_reply(reply: &Message, client: &Client) {
    let body = reply.body();
    let Ok(namespaces) = body.deserialize::<HashMap<&str, HashMap<&str, Variant<'_>>>>() else {
        return;
    };
    for (namespace, key) in PORTAL_KEYS {
        if let Some(value) = namespaces.get(namespace).and_then(|keys| keys.get(key)) {
            client.value(namespace, key, &portal_value(value, 0));
        }
    }
}

/// A `Get` answer, a `v`, handed to `client`; a body of another signature is refused.
fn read_reply(reply: &Message, namespace: &str, key: &str, client: &Client) {
    let body = reply.body();
    let value = body
        .deserialize::<Variant<'_>>()
        .map_or(PortalValue::Other, |value| portal_value(&value, 0));
    client.value(namespace, key, &value);
}

/// A `SettingChanged` signal, `(ssv)`, handed to `client`; another body is ignored.
fn setting_changed(message: &Message, client: &Client) {
    client.guarded(|| {
        let body = message.body();
        let Ok((namespace, key, value)) = body.deserialize::<(&str, &str, Variant<'_>)>() else {
            return;
        };
        client.value(namespace, key, &portal_value(&value, 0));
    });
}

/// A `PropertiesChanged` signal of the power profile portal, `(sa{sv}as)`: the power-saver
/// property when it is among the changed ones.
fn power_profile_changed(message: &Message, client: &Client) {
    client.guarded(|| {
        let body = message.body();
        let Ok((interface, changed, _)) =
            body.deserialize::<(&str, HashMap<&str, Variant<'_>>, Vec<&str>)>()
        else {
            return;
        };
        if interface != POWER_PROFILE_MONITOR {
            return;
        }
        if let Some(value) = changed.get(POWER_SAVER_ENABLED) {
            client.value(interface, POWER_SAVER_ENABLED, &portal_value(value, 0));
        }
    });
}

/// The decoder's view of `value`: the types the portal's keys use, a variant at most
/// [`MAX_VARIANT_LAYERS`] deep (one deeper is kept as a variant of [`PortalValue::Other`], which
/// the decoder refuses), a string of at most [`MAX_BUTTON_LAYOUT_BYTES`] bytes, and
/// [`PortalValue::Other`] for the rest.
pub(super) fn portal_value(value: &Variant<'_>, depth: usize) -> PortalValue {
    match value {
        Variant::U32(number) => PortalValue::U32(*number),
        Variant::Bool(on) => PortalValue::Bool(*on),
        Variant::F64(number) => PortalValue::F64(*number),
        // A longer string is not copied: the decoder refuses it as another type.
        Variant::Str(text) if text.len() <= MAX_BUTTON_LAYOUT_BYTES => {
            PortalValue::Str(text.as_str().to_owned())
        }
        Variant::Structure(structure) => match structure.fields() {
            [Variant::F64(red), Variant::F64(green), Variant::F64(blue)] => {
                PortalValue::Rgb(*red, *green, *blue)
            }
            _ => PortalValue::Other,
        },
        Variant::Variant(inner) if depth < MAX_VARIANT_LAYERS => {
            PortalValue::Variant(Box::new(portal_value(inner, depth + 1)))
        }
        Variant::Variant(_) => PortalValue::Variant(Box::new(PortalValue::Other)),
        _ => PortalValue::Other,
    }
}
