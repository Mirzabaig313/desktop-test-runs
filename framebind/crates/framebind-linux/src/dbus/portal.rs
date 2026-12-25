//! The `framebind-dbus` thread's body on Linux: the session bus, the settings portal's `ReadAll`
//! and `SettingChanged`, and the power profile portal's property, through `zbus` on an executor
//! this thread drives (`internal_executor(false)`), so `zbus` starts no executor thread.
//!
//! Every wait races the host's stop ([`Stop::fired`]), so the close ends the thread wherever it
//! waits. The connection is made only to a Unix socket: an address of another transport (a
//! program to run, TCP) is not used. The connection has [`START_BOUND`] and each call
//! [`CALL_BOUND`], so a portal that answers one of the two reads and not the other still gives
//! that one.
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
use std::time::Duration;

use futures_lite::{FutureExt, StreamExt};
use zbus::address::transport::Transport;
use zbus::connection::Builder;
use zbus::message::Message;
use zbus::proxy::CacheProperties;
use zbus::zvariant::Value;
use zbus::{Address, Connection, Proxy};

use super::settings::{
    MAX_VARIANT_LAYERS, PORTAL_KEYS, PORTAL_NAMESPACES, POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED,
    PortalValue,
};
use super::{Client, Stop};

/// The portal's bus name.
const PORTAL: &str = "org.freedesktop.portal.Desktop";
/// The portal's object.
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The longest the connection takes before the start gives up.
const START_BOUND: Duration = Duration::from_secs(3);
/// The longest one method call waits for its answer: the first read may start the portal.
const CALL_BOUND: Duration = Duration::from_secs(2);

/// The thread's body: follows the portal on the session bus until the stop fires, or until the
/// bus goes.
pub(super) fn serve(client: &Client, stop: &Stop) {
    serve_at(Address::session().ok(), client, stop);
}

/// [`serve`] on the bus at `address`, `None` when the session has none.
pub(super) fn serve_at(address: Option<Address>, client: &Client, stop: &Stop) {
    zbus::block_on(stop.fired().or(follow(address, client)));
}

/// What a change on the bus is about.
enum Event {
    Setting(Message),
    PowerProfile(Message),
}

/// Connects, reads, then hands each change to `client` until the bus goes.
async fn follow(address: Option<Address>, client: &Client) {
    let Some(connection) = connect(address).or(after(START_BOUND)).await else {
        client.unavailable();
        return;
    };
    let ticker = async {
        loop {
            connection.executor().tick().await;
        }
    };
    if follow_portal(&connection, client)
        .or(ticker)
        .await
        .is_none()
    {
        client.unavailable();
    }
}

/// `None` after `bound`.
async fn after<T>(bound: Duration) -> Option<T> {
    async_io::Timer::after(bound).await;
    None
}

/// The bus at `address`, over a Unix socket only.
async fn connect(address: Option<Address>) -> Option<Connection> {
    let address = address?;
    if !matches!(address.transport(), Transport::Unix(_)) {
        return None;
    }
    Builder::address(address)
        .ok()?
        .internal_executor(false)
        .method_timeout(CALL_BOUND)
        .build()
        .await
        .ok()
}

/// Reads every key, subscribes to the changes and reads again, then follows the changes until
/// the bus goes. `None` when the portal answered nothing.
async fn follow_portal(connection: &Connection, client: &Client) -> Option<()> {
    let settings = proxy(connection, SETTINGS).await?;
    let properties = proxy(connection, PROPERTIES).await?;
    // The first read comes before the subscriptions, so the UI thread's wait for it holds as
    // few round trips as it can; the read after them gives a change made in between.
    let answered = read_all(&settings, &properties, client).await;
    client.first_read_done();
    if !answered {
        return None;
    }
    let changed = settings.receive_signal("SettingChanged").await.ok()?;
    let power = properties
        .receive_signal_with_args("PropertiesChanged", &[(0, POWER_PROFILE_MONITOR)])
        .await
        .ok()?;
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

/// A proxy of the portal's object for `interface`, with no property cache.
async fn proxy(connection: &Connection, interface: &'static str) -> Option<Proxy<'static>> {
    zbus::proxy::Builder::<Proxy<'static>>::new(connection)
        .destination(PORTAL)
        .ok()?
        .path(PORTAL_PATH)
        .ok()?
        .interface(interface)
        .ok()?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}

/// Reads every key, with one `ReadAll` of [`PORTAL_NAMESPACES`], and the power-saver property,
/// the two calls at once, into `client`. True when the portal answered either.
async fn read_all(settings: &Proxy<'_>, properties: &Proxy<'_>, client: &Client) -> bool {
    let namespaces = PORTAL_NAMESPACES.as_slice();
    let power = (POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED);
    let (all, power) = futures_lite::future::zip(
        settings.call_method("ReadAll", &(namespaces,)),
        properties.call_method("Get", &power),
    )
    .await;
    if let Ok(reply) = &all {
        client.guarded(|| read_all_reply(reply, client));
    }
    if let Ok(reply) = &power {
        client.guarded(|| read_reply(reply, POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED, client));
    }
    all.is_ok() || power.is_ok()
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
/// the decoder refuses), and [`PortalValue::Other`] for the rest.
pub(super) fn portal_value(value: &Value<'_>, depth: usize) -> PortalValue {
    match value {
        Value::U32(number) => PortalValue::U32(*number),
        Value::Bool(on) => PortalValue::Bool(*on),
        Value::F64(number) => PortalValue::F64(*number),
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
