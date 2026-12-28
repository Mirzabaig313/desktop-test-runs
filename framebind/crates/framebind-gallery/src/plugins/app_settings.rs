//! The App settings card: the theme choice, the home screen's own control, and whether the choice is
//! kept for the next start ([`KeptTheme`](crate::kept_theme::KeptTheme)).

use framebind_core::{LiveRegion, View};
use framebind_widgets::{SPACE, card, text};

use crate::home::theme_control;
use crate::{Gallery, card_header};

/// The card.
pub(crate) fn app_settings_card(g: Gallery) -> impl View {
    card((
        card_header("App settings", "the theme"),
        theme_control(g),
        text(move || g.kept_theme.line().to_owned())
            .name("Theme setting")
            .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}
