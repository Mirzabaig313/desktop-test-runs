//! The reply writers, in the layouts of `plugins/live-update/wire-vectors.txt`: the twins of the
//! reply readers in `wire`. Kotlin twin `LiveWire`. No reply holds a text.

use framebind_core::plugin::Writer;

use super::{Outcome, ShowReply};
use crate::{Access, Promotion, PromotionAccess};

/// The reply of `ACCESS` and `REQUEST_NOTIFICATIONS`.
pub(crate) fn access_reply(access: Access) -> Vec<u8> {
    let promotion = match access.promotion {
        PromotionAccess::Allowed => 0,
        PromotionAccess::NotAllowed => 1,
        PromotionAccess::Unsupported => 2,
    };
    let mut w = Writer::new();
    w.bool(access.notifications)
        .u8(promotion)
        .u32(access.platform_level);
    w.finish()
}

/// The reply of `OPEN_PROMOTION_SETTINGS`.
pub(crate) fn opened_reply(opened: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.bool(opened);
    w.finish()
}

/// The reply of `SHOW`.
pub(crate) fn show_reply(reply: ShowReply) -> Vec<u8> {
    let outcome = match reply.outcome {
        Outcome::Shown => 0,
        Outcome::NotificationsOff => 1,
        Outcome::ChannelOff => 2,
        Outcome::Removed => 3,
    };
    let promotion = match reply.promotion {
        Promotion::Promoted => 0,
        Promotion::Requested => 1,
        Promotion::NotAllowed => 2,
        Promotion::Unsupported => 3,
    };
    let mut w = Writer::new();
    w.u8(outcome).u8(promotion);
    w.finish()
}

/// The reply of `SET_CHANNEL_NAME`, `END` and `END_ALL`.
pub(crate) fn empty_reply() -> Vec<u8> {
    Vec::new()
}
