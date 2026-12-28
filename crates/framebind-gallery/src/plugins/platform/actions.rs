//! The Platform actions card: a button for each request to the host.

use framebind_core::{Haptic, View, haptic, open_app_settings, open_url, share_text};
use framebind_widgets::{SPACE, button, card, row};

use crate::card_header;

const LINK: &str = "https://example.com";

const SHARE_TEXT: &str = "Shared from the Platform card";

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

pub(crate) fn actions_card() -> impl View {
    // A refused request does nothing, and the card has no line to show that on.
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
