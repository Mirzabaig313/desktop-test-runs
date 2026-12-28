//! The Connectivity card, which follows the network while the page is shown.

use framebind_core::{LiveRegion, View};
use framebind_plugin_connectivity::{Connectivity, NetworkKind, watch};
use framebind_widgets::{SPACE, card, text};

use crate::card_header;

/// Before the first answer, and where no platform half answers. That is not the same as offline.
const NOT_KNOWN: &str = "Not known";

/// The watch belongs to the card's scope, so leaving the page stops it.
pub(crate) fn connectivity_card() -> impl View {
    let state = watch();
    card((
        card_header("Connectivity", "live"),
        text(move || {
            state
                .get()
                .map_or_else(|| NOT_KNOWN.to_owned(), connectivity_line)
        })
        .name("Connectivity")
        .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}

fn connectivity_line(now: Connectivity) -> String {
    let online = if now.online { "Online" } else { "Offline" };
    let metered = if now.metered {
        "metered"
    } else {
        "not metered"
    };
    format!("{online}, {metered}, {}", kind_word(now.kind))
}

fn kind_word(kind: NetworkKind) -> &'static str {
    match kind {
        NetworkKind::None => "none",
        NetworkKind::Wifi => "Wi-Fi",
        NetworkKind::Cellular => "cellular",
        NetworkKind::Wired => "wired",
        // `NetworkKind` is `#[non_exhaustive]`.
        _ => "other",
    }
}
