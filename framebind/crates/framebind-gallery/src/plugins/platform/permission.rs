//! The Permission card: the demo plugin's notification access, the worked example of the
//! permission base. "Check notification access" reads the state, "Ask for access" asks through
//! the system's dialog, and "Open app settings" shows while the permission is blocked, the one
//! way back. The check button is named apart from the live update card's "Check access" on the
//! same page, so a screen reader and a press by name find one control.

use std::rc::Rc;

use framebind_core::plugin::{PermissionState, PluginError};
use framebind_core::{LiveRegion, Signal, View, open_app_settings, signal};
use framebind_plugin_demo::{access, request_access};
use framebind_widgets::{SPACE, button, card};

use super::rebuilt;
use crate::card_header;
use crate::plugins::{Pending, cancel, result_line};

/// What the card knows of the permission: nothing before the first answer, then the last
/// answer.
type Access = Option<Result<PermissionState, PluginError>>;

/// The card. A second tap cancels the call before it, as the page's other cards do.
pub(crate) fn permission_card() -> impl View {
    let state: Signal<Access> = signal(None);
    let pending = Pending::default();
    let check = {
        let pending = Rc::clone(&pending);
        move || {
            cancel(&pending);
            *pending.borrow_mut() = Some(access(move |answer| state.set(Some(answer))));
        }
    };
    let ask = move || {
        cancel(&pending);
        *pending.borrow_mut() = Some(request_access(move |answer| state.set(Some(answer))));
    };
    card((
        card_header("Permission", "notifications"),
        // Named apart from the live update card's "Access" line on the same page; its text is
        // the twin's.
        result_line("Notification access", LiveRegion::Polite, move || {
            format!("Access: {}", state.with(access_word))
        }),
        button("Check notification access").on_tap(check),
        button("Ask for access").on_tap(ask),
        rebuilt(move || -> Option<Box<dyn View>> {
            let blocked = state.with(|s| matches!(s, Some(Ok(PermissionState::Blocked))));
            blocked.then(|| -> Box<dyn View> {
                Box::new(button("Open app settings").on_tap(|| {
                    // In the background core refuses it, and nothing is queued: the user is not
                    // looking at the card then.
                    let _ = open_app_settings();
                }))
            })
        }),
    ))
    .gap(SPACE.s)
}

/// The twin's word for each state, and a fixed line for a failed call.
fn access_word(state: &Access) -> &'static str {
    match state {
        None => "not read",
        Some(Ok(PermissionState::Granted)) => "Granted",
        Some(Ok(PermissionState::Denied)) => "Denied",
        Some(Ok(PermissionState::Blocked)) => "Blocked",
        Some(Ok(PermissionState::NotDeclared)) => "Not declared",
        // No half answers on this platform or in this build.
        Some(Err(PluginError::Missing)) => "unavailable",
        // `PermissionState` may grow; any other error is a read that failed.
        Some(_) => "the read failed",
    }
}
