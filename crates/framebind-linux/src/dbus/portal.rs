//! The body of the `framebind-dbus` thread: follows the settings portal and the session's lock.
//!
//! Every wait races the host's [`Stop`], except the connection's end, which has its own bound.
//! Every call has a time limit.
//!
//! A `zbus` signal stream holds 64 messages. When it is full, `zbus` stops reading the connection,
//! answers included. Streams are therefore read as soon as they exist, also while a call is pending
//! ([`beside`]).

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
/// The longest wait for one answer. The first call may start the portal.
pub(super) const CALL_BOUND_MS: u32 = 2_000;
/// A subscription makes three calls to the bus: two match rules and the name's owner.
pub(super) const SUBSCRIBE_BOUND_MS: u32 = 3 * CALL_BOUND_MS;

/// Runs until the stop fires.
pub(super) fn serve(client: &Client, stop: &Stop) {
    let pauses = Pauses::OF_THE_HOST;
    block_on(future::zip(
        Box::pin(serve_session_bus(&Bus::Session, client, stop, pauses)),
        Box::pin(serve_system_bus(&Bus::System, client, stop, pauses)),
    ));
}

/// The size of the two futures in bytes.
#[cfg(test)]
pub(super) fn sizes(client: &Client, stop: &Stop) -> [usize; 2] {
    let pauses = Pauses::OF_THE_HOST;
    [
        size_of_val(&serve_session_bus(&Bus::Session, client, stop, pauses)),
        size_of_val(&serve_system_bus(&Bus::System, client, stop, pauses)),
    ]
}

/// Only the session bus's half of [`serve`].
#[cfg(test)]
pub(super) fn serve_at(bus: &Bus, client: &Client, stop: &Stop, pauses: Pauses) {
    block_on(serve_session_bus(bus, client, stop, pauses));
}

/// Only the system bus's half of [`serve`].
#[cfg(test)]
pub(super) fn serve_system_at(bus: &Bus, client: &Client, stop: &Stop, pauses: Pauses) {
    block_on(serve_system_bus(bus, client, stop, pauses));
}

/// Follows the settings portal and the screen savers.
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

/// Follows `systemd-logind`, if there is one.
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

enum Event {
    Setting(Message),
    PowerProfile(Message),
}

/// `None` for an error or after `bound_ms`.
pub(super) fn bounded<T>(
    bound_ms: u32,
    call: impl Future<Output = zbus::Result<T>>,
) -> impl Future<Output = Option<T>> {
    let call = Box::pin(call);
    async move { within(bound_ms, call).await?.ok() }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answered {
    Yes,
    /// Only errors came back.
    Absent,
    /// At least one call timed out, and none succeeded.
    Silent,
}

/// Follows the settings until the connection is lost. Waits for a missing portal, and asks a silent
/// one again after a pause.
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

/// Returns once the portal's name has an owner, or `None` when the connection is lost.
async fn wait_for_portal(connection: &Connection) -> Option<()> {
    let portal = portal_object(connection, PORTAL_PATH, SETTINGS).await?;
    let mut owners = bounded(SUBSCRIBE_BOUND_MS, portal.receive_owner_changed()).await?;
    while owners.next().await?.is_none() {}
    Some(())
}

/// Returns [`Answered::Yes`] when the connection was lost after a successful read.
async fn follow_portal(connection: &Connection, client: &Client) -> Answered {
    let settings = portal_object(connection, PORTAL_PATH, SETTINGS).await;
    let properties = portal_object(connection, PORTAL_PATH, PROPERTIES).await;
    let (Some(settings), Some(properties)) = (settings, properties) else {
        return Answered::Absent;
    };
    // Read before subscribing, because the UI thread waits for this. `follow_changes` reads again
    // to catch a change in between.
    let answered = read_all(&settings, &properties, client).await;
    if answered != Answered::Yes {
        return answered;
    }
    client.first_read_done();
    follow_changes(&settings, &properties, client).await;
    Answered::Yes
}

/// Returns when the connection is lost.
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

/// Reads all settings and the power-saver property at the same time. One success is enough.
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

/// Decodes `a{sa{sv}}` and passes the [`PORTAL_KEYS`] on in their order.
pub(super) fn read_all_reply(reply: &Message, client: &Client) {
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

/// Decodes `v`. Another type is refused.
pub(super) fn read_reply(reply: &Message, namespace: &str, key: &str, client: &Client) {
    let body = reply.body();
    let value = body
        .deserialize::<Variant<'_>>()
        .map_or(PortalValue::Other, |value| portal_value(&value, 0));
    client.value(namespace, key, &value);
}

/// Decodes `(ssv)`.
pub(super) fn setting_changed(message: &Message, client: &Client) {
    client.guarded(|| {
        let body = message.body();
        let Ok((namespace, key, value)) = body.deserialize::<(&str, &str, Variant<'_>)>() else {
            return;
        };
        client.value(namespace, key, &portal_value(&value, 0));
    });
}

/// Decodes `(sa{sv}as)` and passes the power-saver property on.
pub(super) fn power_profile_changed(message: &Message, client: &Client) {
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

/// Converts the types that the portal's keys use. Anything else, variants nested too deep included,
/// becomes [`PortalValue::Other`], which the decoder refuses.
pub(super) fn portal_value(value: &Variant<'_>, depth: usize) -> PortalValue {
    match value {
        Variant::U32(number) => PortalValue::U32(*number),
        Variant::Bool(on) => PortalValue::Bool(*on),
        Variant::F64(number) => PortalValue::F64(*number),
        // A longer string is not copied.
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
