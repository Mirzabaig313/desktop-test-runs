//! Whether a screen reader is on, on the session bus: the accessibility bus's
//! `org.a11y.Status` `IsEnabled`, the one property `accesskit_unix` 0.24.1 watches
//! (`StatusProxy::receive_is_enabled_changed` in its `context.rs`), so the host makes the adapter
//! exactly when the adapter would have turned itself on.
//!
//! The signal stream comes first and the read after it, so a change in between is not lost. The
//! stream is a `zbus` proxy's, which takes a signal only from the current owner of
//! `org.a11y.Bus`, so another peer cannot switch the adapter on. With no such name, or no answer
//! within the call's bound, the read gives nothing and the screen reader stays off; the stream
//! still follows a launcher that comes later. A value of another type is refused once
//! ([`Client::screen_reader`]).

use std::collections::HashMap;

use futures_lite::StreamExt;
use zbus::message::Message;
use zbus::proxy::CacheProperties;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

use super::Client;
use super::portal::{CALL_BOUND_MS, PROPERTIES, SUBSCRIBE_BOUND_MS, bounded, portal_value};
use super::settings::PortalValue;

/// The accessibility bus's launcher on the session bus.
pub(super) const A11Y_BUS: &str = "org.a11y.Bus";
/// Its object.
pub(super) const A11Y_PATH: &str = "/org/a11y/bus";
/// The interface of the switch.
pub(super) const A11Y_STATUS: &str = "org.a11y.Status";
/// The property a screen reader sets while it runs.
pub(super) const IS_ENABLED: &str = "IsEnabled";

/// Follows `IsEnabled` until the bus goes: its changes, then its value, into `client`.
pub(super) async fn follow_a11y_status(connection: &Connection, client: &Client) {
    let Some(properties) = status_object(connection).await else {
        return;
    };
    let changes = properties.receive_signal_with_args("PropertiesChanged", &[(0, A11Y_STATUS)]);
    let Some(mut changes) = bounded(SUBSCRIBE_BOUND_MS, changes).await else {
        return;
    };
    let read = properties.call_method("Get", &(A11Y_STATUS, IS_ENABLED));
    if let Some(reply) = bounded(CALL_BOUND_MS, read).await {
        client.guarded(|| {
            let body = reply.body();
            let value = body
                .deserialize::<Value<'_>>()
                .map_or(PortalValue::Other, |value| portal_value(&value, 0));
            client.screen_reader(&value);
        });
    }
    while let Some(message) = changes.next().await {
        status_changed(&message, client);
    }
}

/// The properties of the launcher's object, with no property cache; `None` for a name the
/// builder refuses. It sends nothing.
async fn status_object(connection: &Connection) -> Option<Proxy<'static>> {
    zbus::proxy::Builder::<Proxy<'static>>::new(connection)
        .destination(A11Y_BUS)
        .ok()?
        .path(A11Y_PATH)
        .ok()?
        .interface(PROPERTIES)
        .ok()?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}

/// A `PropertiesChanged` signal, `(sa{sv}as)`: `IsEnabled` when it is among the changed ones;
/// another body is ignored.
pub(super) fn status_changed(message: &Message, client: &Client) {
    client.guarded(|| {
        let body = message.body();
        let Ok((interface, changed, _)) =
            body.deserialize::<(&str, HashMap<&str, Value<'_>>, Vec<&str>)>()
        else {
            return;
        };
        if interface != A11Y_STATUS {
            return;
        }
        if let Some(value) = changed.get(IS_ENABLED) {
            client.screen_reader(&portal_value(value, 0));
        }
    });
}
