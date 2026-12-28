//! The Permission card: reads and asks for the demo plugin's notification permission. While it is
//! blocked, a button opens the app's settings, the only place to allow it again.

use std::rc::Rc;

use framebind_core::plugin::{PermissionState, PluginError};
use framebind_core::{LiveRegion, Signal, View, open_app_settings, signal};
use framebind_plugin_demo::{access, request_access};
use framebind_widgets::{SPACE, button, card, text};

use super::rebuilt;
use crate::card_header;
use crate::plugins::{Pending, restart};

/// `None` before the first answer.
type Access = Option<Result<PermissionState, PluginError>>;

pub(crate) fn permission_card() -> impl View {
    let state: Signal<Access> = signal(None);
    let pending = Pending::default();
    let check = {
        let pending = Rc::clone(&pending);
        move || restart(&pending, || access(move |answer| state.set(Some(answer))))
    };
    let ask = move || {
        restart(&pending, || {
            request_access(move |answer| state.set(Some(answer)))
        })
    };
    card((
        card_header("Permission", "notifications"),
        // Not "Access": the live update card has a line of that name on the same page.
        text(move || format!("Access: {}", state.with(access_word)))
            .name("Notification access")
            .live(LiveRegion::Polite),
        button("Check notification access").on_tap(check),
        button("Ask for access").on_tap(ask),
        rebuilt(move || -> Option<Box<dyn View>> {
            let blocked = state.with(|s| matches!(s, Some(Ok(PermissionState::Blocked))));
            blocked.then(|| -> Box<dyn View> {
                Box::new(button("Open app settings").on_tap(|| {
                    // The host refuses this only in the background, where nobody sees the card.
                    let _ = open_app_settings();
                }))
            })
        }),
    ))
    .gap(SPACE.s)
}

fn access_word(state: &Access) -> &'static str {
    match state {
        None => "not read",
        Some(Ok(PermissionState::Granted)) => "Granted",
        Some(Ok(PermissionState::Denied)) => "Denied",
        Some(Ok(PermissionState::Blocked)) => "Blocked",
        Some(Ok(PermissionState::NotDeclared)) => "Not declared",
        // Nothing answers in this build.
        Some(Err(PluginError::Missing)) => "unavailable",
        // A failed read, or a state added later.
        Some(_) => "the read failed",
    }
}
