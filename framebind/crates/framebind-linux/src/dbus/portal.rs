//! The `framebind-dbus` thread's body on Linux: the session bus, the settings portal's `ReadAll`
//! and `SettingChanged`, the power profile portal's property, the screen savers' signals and the
//! screen reader's switch, and
//! the system bus for `systemd-logind`'s (`super::session`), through `zbus` on an executor
//! this thread drives. The connection is `framebind-portal`'s, as the plugins' halves' are: made to
//! a Unix socket only, with no executor thread, told the app's id before anything else, and ended
//! so that nothing of it stays.
//!
//! Every wait but the connection's end races the host's stop ([`Stop::fired`]), so the close ends
//! the thread wherever it waits; the end has a bound of its own ([`END_BOUND_MS`]). The connection
//! has [`START_BOUND_MS`], the app's id included, and each call [`CALL_BOUND_MS`], so a portal that
//! answers one of the two reads and not the other still gives that one.
//!
//! Two threads of the crates under `zbus` serve the connection: `async-io`'s reactor thread
//! (`async-io`, one per process, made on first use and never ended; at rest it blocks in the
//! reactor) and a thread of the `blocking` crate's pool (`blocking-<n>`), which makes the
//! socket's `connect` and ends after 500 ms idle. That end holds in `blocking` 1.6.2, the version
//! the workspace pins: in 1.7.0 the pool's one thread never ends and wakes every 500 ms
//! (`tests/blocking_pool.rs`).
//!
//! The signal streams are `zbus` proxies' streams, which take a signal only from the portal's
//! current owner, so another peer on the bus cannot send a setting. A proxy's stream has no
//! setting for its queue: each holds at most `zbus`'s 64 messages, and at the bound the
//! connection's reader waits until this thread reads the stream.

use std::collections::HashMap;

use framebind_portal::{Bus, PORTAL_PATH, connect, drive, end_connection, portal_object, within};
use futures_lite::{FutureExt, StreamExt};
use zbus::message::Message;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

use super::a11y_status::follow_a11y_status;
use super::session::{follow_logind, follow_screen_savers};
use super::settings::{
    MAX_BUTTON_LAYOUT_BYTES, MAX_VARIANT_LAYERS, PORTAL_KEYS, PORTAL_NAMESPACES,
    POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED, PortalValue,
};
use super::{Client, Stop};

const SETTINGS: &str = "org.freedesktop.portal.Settings";
pub(super) const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The longest the connection takes before the start gives up, in milliseconds.
const START_BOUND_MS: u32 = 3_000;
/// The longest one method call waits for its answer, in milliseconds: the first read may start the
/// portal.
pub(super) const CALL_BOUND_MS: u32 = 2_000;
/// The longest one subscription takes: it is three calls of the bus itself (two match rules and the
/// name's owner).
pub(super) const SUBSCRIBE_BOUND_MS: u32 = 3 * CALL_BOUND_MS;
/// The longest the connection's end takes, in milliseconds. It waits for no other process, and is
/// within the close's wait for the thread (`CLOSE_WAIT`), as `framebind-portal`'s own bound, all of
/// that wait, is not.
const END_BOUND_MS: u32 = 250;

/// The thread's body: follows the settings and the session's lock on the session bus and the
/// system bus until the stop fires, or until both buses go.
pub(super) fn serve(client: &Client, stop: &Stop) {
    zbus::block_on(futures_lite::future::zip(
        serve_session_bus(&Bus::Session, client, stop),
        serve_system_bus(&Bus::System, client, stop),
    ));
}

/// The session bus's half of [`serve`] alone, on `bus`.
#[cfg(test)]
pub(super) fn serve_at(bus: &Bus, client: &Client, stop: &Stop) {
    zbus::block_on(serve_session_bus(bus, client, stop));
}

/// The system bus's half of [`serve`] alone, on `bus`.
#[cfg(test)]
pub(super) fn serve_system_at(bus: &Bus, client: &Client, stop: &Stop) {
    zbus::block_on(serve_system_bus(bus, client, stop));
}

/// Follows the settings portal, the screen savers and the screen reader's switch
/// (`super::a11y_status`) on `bus`. Without the portal, the other two alone.
async fn serve_session_bus(bus: &Bus, client: &Client, stop: &Stop) {
    let settings_and_savers = async |connection: &Connection| {
        // Each follower on the heap: `zbus`'s futures are large, a debug build's most of all, and
        // three of them inline in one state machine, polled on this thread's default stack,
        // overflowed it once the accessibility bus was activated (a GitHub run, 2026-12-28).
        let settings = Box::pin(async {
            if follow_portal(connection, client).await.is_none() {
                client.unavailable();
            }
        });
        let savers = Box::pin(follow_screen_savers(connection, client));
        let screen_reader = Box::pin(follow_a11y_status(connection, client));
        futures_lite::future::zip(futures_lite::future::zip(settings, savers), screen_reader).await;
    };
    if !on_bus(bus, stop, settings_and_savers).await {
        client.unavailable();
    }
}

/// Follows `systemd-logind` on `bus`. Without it, or in a sandbox that hides it, nothing.
async fn serve_system_bus(bus: &Bus, client: &Client, stop: &Stop) {
    let logind = async |connection: &Connection| {
        follow_logind(connection, client).await;
    };
    on_bus(bus, stop, logind).await;
}

/// Runs `follow` on a connection to `bus` until it ends or the stop fires, and ends the
/// connection. False when there was none, true also when the stop came before it.
async fn on_bus(bus: &Bus, stop: &Stop, follow: impl AsyncFnOnce(&Connection)) -> bool {
    let start = within(START_BOUND_MS, connect(bus));
    let Some(connection) = unless_stopped(stop, start).await else {
        return true;
    };
    let Some(connection) = connection.flatten() else {
        return false;
    };
    // What used the connection is dropped with this statement, stopped or not.
    unless_stopped(stop, follow(&connection).or(drive(&connection))).await;
    within(END_BOUND_MS, end_connection(connection)).await;
    true
}

/// `step`'s value, or `None` once the host's stop fired, at which `step` is dropped.
async fn unless_stopped<T>(stop: &Stop, step: impl Future<Output = T>) -> Option<T> {
    let stopped = async {
        stop.fired().await;
        None
    };
    stopped.or(async { Some(step.await) }).await
}

/// What a change on the bus is about.
enum Event {
    Setting(Message),
    PowerProfile(Message),
}

/// `call`'s value, `None` for an error or for none within `bound_ms` milliseconds.
pub(super) async fn bounded<T>(
    bound_ms: u32,
    call: impl Future<Output = zbus::Result<T>>,
) -> Option<T> {
    within(bound_ms, call).await?.ok()
}

/// Reads every key, subscribes to the changes and reads again, then follows the changes until
/// the bus goes. `None` when the portal answered nothing.
async fn follow_portal(connection: &Connection, client: &Client) -> Option<()> {
    let settings = portal_object(connection, PORTAL_PATH, SETTINGS).await?;
    let properties = portal_object(connection, PORTAL_PATH, PROPERTIES).await?;
    // The first read comes before the subscriptions, so the UI thread's wait for it holds as
    // few round trips as it can; the read after them gives a change made in between.
    let answered = read_all(&settings, &properties, client).await;
    client.first_read_done();
    if !answered {
        return None;
    }
    let changed = settings.receive_signal("SettingChanged");
    let changed = bounded(SUBSCRIBE_BOUND_MS, changed).await?;
    let power =
        properties.receive_signal_with_args("PropertiesChanged", &[(0, POWER_PROFILE_MONITOR)]);
    let power = bounded(SUBSCRIBE_BOUND_MS, power).await?;
    read_all(&settings, &properties, client).await;
    let mut events = changed
        .map(Event::Setting)
        .or(power.map(Event::PowerProfile));
    while let Some(event) = events.next().await {
        match event {
            Event::Setting(message) => setting_changed(&message, client),
            Event::PowerProfile(message) => power_profile_changed(&message, client),
        }
    }
    Some(())
}

/// Reads every key, with one `ReadAll` of [`PORTAL_NAMESPACES`], and the power-saver property,
/// the two calls at once, into `client`. True when the portal answered either.
async fn read_all(settings: &Proxy<'_>, properties: &Proxy<'_>, client: &Client) -> bool {
    let namespaces = PORTAL_NAMESPACES.as_slice();
    let power = (POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED);
    let (all, power) = futures_lite::future::zip(
        bounded(
            CALL_BOUND_MS,
            settings.call_method("ReadAll", &(namespaces,)),
        ),
        bounded(CALL_BOUND_MS, properties.call_method("Get", &power)),
    )
    .await;
    if let Some(reply) = &all {
        client.guarded(|| read_all_reply(reply, client));
    }
    if let Some(reply) = &power {
        client.guarded(|| read_reply(reply, POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED, client));
    }
    all.is_some() || power.is_some()
}

/// A `ReadAll` answer, `a{sa{sv}}`: each of the [`PORTAL_KEYS`] it holds handed to `client`, in
/// their order; the other keys are not looked at, and a body of another signature gives nothing.
fn read_all_reply(reply: &Message, client: &Client) {
    let body = reply.body();
    let Ok(namespaces) = body.deserialize::<HashMap<&str, HashMap<&str, Value<'_>>>>() else {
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
        .deserialize::<Value<'_>>()
        .map_or(PortalValue::Other, |value| portal_value(&value, 0));
    client.value(namespace, key, &value);
}

/// A `SettingChanged` signal, `(ssv)`, handed to `client`; another body is ignored.
fn setting_changed(message: &Message, client: &Client) {
    client.guarded(|| {
        let body = message.body();
        let Ok((namespace, key, value)) = body.deserialize::<(&str, &str, Value<'_>)>() else {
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
            body.deserialize::<(&str, HashMap<&str, Value<'_>>, Vec<&str>)>()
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
pub(super) fn portal_value(value: &Value<'_>, depth: usize) -> PortalValue {
    match value {
        Value::U32(number) => PortalValue::U32(*number),
        Value::Bool(on) => PortalValue::Bool(*on),
        Value::F64(number) => PortalValue::F64(*number),
        // A longer string is not copied: the decoder refuses it as another type.
        Value::Str(text) if text.len() <= MAX_BUTTON_LAYOUT_BYTES => {
            PortalValue::Str(text.as_str().to_owned())
        }
        Value::Structure(structure) => match structure.fields() {
            [Value::F64(red), Value::F64(green), Value::F64(blue)] => {
                PortalValue::Rgb(*red, *green, *blue)
            }
            _ => PortalValue::Other,
        },
        Value::Value(inner) if depth < MAX_VARIANT_LAYERS => {
            PortalValue::Variant(Box::new(portal_value(inner, depth + 1)))
        }
        Value::Value(_) => PortalValue::Variant(Box::new(PortalValue::Other)),
        _ => PortalValue::Other,
    }
}
