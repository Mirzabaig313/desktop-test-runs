//! The writers of the replies and the event, in the layouts of
//! `plugins/notifications/wire-vectors.txt`: the twins of the readers in `wire`. None holds a text.

use framebind_core::plugin::{PermissionState, Writer};

use super::PostAnswer;
use crate::{Abilities, Tap, wire};

/// The reply of a show and of a schedule that the system was asked for.
pub(crate) fn post_reply(answer: PostAnswer) -> Vec<u8> {
    vec![match answer {
        PostAnswer::Taken => 0,
        PostAnswer::NotificationsOff => 1,
        PostAnswer::ChannelOff => 2,
    }]
}

/// The reply of a schedule on a system that schedules nothing.
pub(crate) fn not_on_this_system_reply() -> Vec<u8> {
    vec![3]
}

/// The reply of a remove and of a clear.
pub(crate) fn empty_reply() -> Vec<u8> {
    Vec::new()
}

/// The reply of an access and of a request for it.
pub(crate) fn access_reply(state: PermissionState) -> Vec<u8> {
    vec![state.to_wire()]
}

/// The reply of an open of the settings.
pub(crate) fn opened_reply(opened: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.bool(opened);
    w.finish()
}

/// The reply of an ask for the abilities: a flag for each field, in the order of the struct.
pub(crate) fn abilities_reply(abilities: Abilities) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(wire::VERSION)
        .bool(abilities.hides_on_lock_screen)
        .bool(abilities.schedules_while_closed)
        .bool(abilities.tells_place_of_tap)
        .bool(abilities.reports_when_off)
        .bool(abilities.asks_permission);
    w.finish()
}

/// The payload of a tap's event.
pub(crate) fn tap_event(tap: Tap) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(wire::VERSION)
        .u32(tap.id.number())
        .u32(tap.place.number());
    w.finish()
}
