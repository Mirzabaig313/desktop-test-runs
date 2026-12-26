//! The Platform actions card: one host request a button, with the twin's labels and texts.

use framebind_core::{Haptic, View, haptic, open_app_settings, open_url, share_text};
use framebind_widgets::{SPACE, button, card, row};

use crate::card_header;

/// The link the Open link button opens, the twin's `PlatformModel.LINK`.
const LINK: &str = "https://example.com";

/// The text the Share text button shares, the twin's `PlatformModel.SHARE_TEXT`.
const SHARE_TEXT: &str = "Shared from the Platform card";

/// The eight haptic buttons in the order of [`Haptic`], the twin's `PlatformModel.HAPTICS`.
const HAPTICS: [(&str, Haptic); 8] = [
    ("Tap", Haptic::Tap),
    ("Long press", Haptic::LongPress),
    ("Selection", Haptic::Selection),
    ("Toggle on", Haptic::ToggleOn),
    ("Toggle off", Haptic::ToggleOff),
    ("Confirm", Haptic::Confirm),
    ("Reject", Haptic::Reject),
    ("Threshold", Haptic::Threshold),
];

/// The card: Open link, Share text, the haptics and Open app settings, in one row that wraps,
/// as the twin's. A
/// request core refuses (the app in the background) queues nothing, and there is nothing to
/// show for it: the host's actions answer no result.
pub(crate) fn actions_card() -> impl View {
    // A refusal queues nothing, and the card has no line to show it on, as the twin has none
    // for a start no app takes.
    let mut buttons = vec![
        button("Open link").on_tap(|| {
            let _ = open_url(LINK);
        }),
        button("Share text").on_tap(|| {
            let _ = share_text(SHARE_TEXT);
        }),
    ];
    buttons.extend(
        HAPTICS
            .iter()
            .map(|&(label, kind)| button(label).on_tap(move || haptic(kind))),
    );
    buttons.push(button("Open app settings").on_tap(|| {
        let _ = open_app_settings();
    }));
    card((
        card_header("Platform actions", "host requests"),
        row(buttons).wrap().gap(SPACE.s),
    ))
    .gap(SPACE.s)
}
