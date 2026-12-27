//! What a call to the app's name on the bus holds. Any program of the user can make one, so all of
//! it is hostile input: what is not one of the two calls below, exactly, is refused.
//!
//! - `ActivateAction`, for the action [`ACTION`] and no other, with one target of two `u32`, an id
//!   under `MAX_NOTIFICATIONS` and a place. That is a tap.
//! - `Activate`, which GNOME makes for a notification with no such action. It tells the app
//!   nothing.
//!
//! A tap may bring an activation token, for the compositor alone. No other text of a call is used, and
//! `Open`, which names files, is refused.

use std::collections::HashMap;

use framebind_plugin_notifications::MAX_NOTIFICATIONS;
use zbus::Variant;
use zbus::message::Message;

use super::ACTION;

/// The interface by which a desktop opens an app.
const APPLICATION: &str = "org.freedesktop.Application";

/// The longest body of a call that is read, in bytes: read whole, one of the bus's 128 MiB takes many
/// times its own size. A desktop's is under 200, and the longest token fits.
pub(super) const MAX_CALL_BYTES: usize = 8_192;

/// The key of the token in what a desktop sends along.
const TOKEN_KEY: &str = "activation-token";

/// A call that the app answers.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum AppCall {
    /// An `Activate`. What it brings is not used: the app is told nothing, so no wake would have the
    /// host look for a token.
    Opened,
    /// A tapped notification.
    Tap {
        /// Its id and its place.
        target: (u32, u32),
        /// As it came: `keep_activation_token` checks it.
        token: Option<String>,
    },
}

/// What a desktop sends along with a call.
type PlatformData<'a> = HashMap<&'a str, Variant<'a>>;

/// Reads a call to the app whose object is at `path`; `None` for one that is refused.
pub(super) fn read_call(message: &Message, path: &str) -> Option<AppCall> {
    let header = message.header();
    let body = message.body();
    if body.len() > MAX_CALL_BYTES
        || header.path()?.as_str() != path
        || header.interface()?.as_str() != APPLICATION
    {
        return None;
    }
    match header.member()?.as_str() {
        "Activate" => {
            body.deserialize::<PlatformData<'_>>().ok()?;
            Some(AppCall::Opened)
        }
        "ActivateAction" => {
            let (action, targets, data) = body
                .deserialize::<(&str, Vec<Variant<'_>>, PlatformData<'_>)>()
                .ok()?;
            if action != ACTION {
                return None;
            }
            Some(AppCall::Tap {
                target: read_target(&targets)?,
                token: token(&data),
            })
        }
        _ => None,
    }
}

/// The id and the place in what came with the action.
fn read_target(targets: &[Variant<'_>]) -> Option<(u32, u32)> {
    let [Variant::Structure(target)] = targets else {
        return None;
    };
    match target.fields() {
        [Variant::U32(id), Variant::U32(place)] if *id < MAX_NOTIFICATIONS => Some((*id, *place)),
        _ => None,
    }
}

fn token(data: &PlatformData<'_>) -> Option<String> {
    match data.get(TOKEN_KEY)? {
        Variant::Str(token) => Some(token.as_str().to_owned()),
        _ => None,
    }
}
