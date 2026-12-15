//! The device badge: the plugin-wrapper proof. It calls the demo plugin's typed API
//! ([`framebind_plugin_demo::device_info`]) as any app would, and shows the answer as one line.
//!
//! Its words ("Device", "Asking…", "Plugin missing", "Unknown") are fixed and have no option:
//! the badge exists to prove the plugin wrapper, not to be shown in an app. A widget meant for
//! apps takes every word a user sees or hears as an `impl Into<TextValue>` option, as
//! the sparkline's and the strength meter's `label` and `describe` do.

use std::cell::RefCell;

use framebind_core::plugin::PluginError;
use framebind_core::{BuildCx, ElementId, LiveRegion, Role, Semantics, View, app_local, signal};
use framebind_widgets::text;

/// One line naming the device's model: see [`device_badge`].
pub struct DeviceBadge;

/// One line, `Device: <model>`, that asks the demo plugin for the device's model when it is
/// built. It reads "Device: Asking…" until the answer comes, "Device: Plugin missing" when no
/// native side answers the plugin's channel ([`PluginError::Missing`]), and "Device: Unknown"
/// when the call fails otherwise. The call belongs to the badge: it is cancelled if the badge
/// goes before the answer comes. The model is kept per app once the plugin gave it, so a badge
/// built after that (a second one, or one built again) shows it at once and makes no call;
/// another app on the same thread asks for itself.
///
/// To a screen reader it is a label named "Device" whose value is the state ("Asking…", the
/// device's name), read as "Device, Asking…", and a polite live region, so the answer is
/// announced when it comes.
pub fn device_badge() -> DeviceBadge {
    DeviceBadge
}

/// The model the plugin gave this app: it does not change while the app runs. A private key
/// type, so no other crate reaches it through `app_local`.
#[derive(Default)]
struct KnownModel(RefCell<Option<String>>);

/// What the badge shows after "Device: ".
#[derive(Clone, Debug, PartialEq)]
enum State {
    Asking,
    Model(String),
    Missing,
    Unknown,
}

impl State {
    fn text(&self) -> &str {
        match self {
            State::Asking => "Asking…",
            State::Model(model) => model,
            State::Missing => "Plugin missing",
            State::Unknown => "Unknown",
        }
    }
}

impl View for DeviceBadge {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let known = app_local::<KnownModel>().0.borrow().clone();
        let state = signal(known.clone().map_or(State::Asking, State::Model));
        // Made in the build, so the call belongs to the badge's scope.
        let _call = known.is_none().then(|| {
            framebind_plugin_demo::device_info(move |reply| {
                state.set(match reply {
                    Ok(info) => {
                        // Looked up again, not captured: the reply runs in the same app.
                        *app_local::<KnownModel>().0.borrow_mut() = Some(info.model.clone());
                        State::Model(info.model)
                    }
                    Err(PluginError::Missing) => State::Missing,
                    Err(_) => State::Unknown,
                });
            })
        });
        let line_text = move || state.with(|s| format!("Device: {}", s.text()));
        let line = text(line_text).max_lines(1).build(cx);
        // The name says what the line is and the value its state, so a screen reader reads
        // "Device, Asking…" and not the name twice.
        cx.bind_semantics(line, move || Semantics {
            role: Role::Label,
            label: Some("Device".to_owned()),
            value: Some(state.with(|s| s.text().to_owned())),
            live: LiveRegion::Polite,
            ..Semantics::default()
        });
        line
    }
}
