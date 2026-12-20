//! The Connectivity card: the connectivity plugin's state, asked once when the card is built and
//! followed through the plugin's change events while the page is shown.

use framebind_core::{LiveRegion, View};
use framebind_plugin_connectivity::{Connectivity, NetworkKind, watch};
use framebind_widgets::{SPACE, card};

use crate::card_header;
use crate::plugins::result_line;

/// The line before the first answer, and where no half answers: "not known", never "offline",
/// as the plugin's docs ask.
const NOT_KNOWN: &str = "Not known";

/// The card. The watch's listener and its first ask belong to the card's scope, so leaving the
/// page stops them.
pub(crate) fn connectivity_card() -> impl View {
    let state = watch();
    card((
        card_header("Connectivity", "live"),
        result_line("Connectivity", LiveRegion::Polite, move || {
            state
                .get()
                .map_or_else(|| NOT_KNOWN.to_owned(), connectivity_line)
        }),
    ))
    .gap(SPACE.s)
}

/// The twin's line: online or offline, metered or not, and the network's kind.
fn connectivity_line(now: Connectivity) -> String {
    let online = if now.online { "Online" } else { "Offline" };
    let metered = if now.metered {
        "metered"
    } else {
        "not metered"
    };
    format!("{online}, {metered}, {}", kind_word(now.kind))
}

/// The twin's word for each kind.
fn kind_word(kind: NetworkKind) -> &'static str {
    match kind {
        NetworkKind::None => "none",
        NetworkKind::Wifi => "Wi-Fi",
        NetworkKind::Cellular => "cellular",
        NetworkKind::Wired => "wired",
        // `NetworkKind` may grow; a kind the gallery does not know is another kind.
        _ => "other",
    }
}
