//! A badge with the device's model, from the demo plugin.
//!
//! Its English words are fixed to keep the example short. A widget for real apps takes them as
//! options, as [`strength_meter`](crate::strength_meter) does.

use std::cell::RefCell;

use framebind_core::plugin::PluginError;
use framebind_core::{BuildCx, ElementId, LiveRegion, Role, Semantics, View, app_local, signal};
use framebind_widgets::text;

/// The view that [`device_badge`] makes.
pub struct DeviceBadge;

/// Shows `Device: <model>` on one line.
///
/// The badge asks the demo plugin when it is built and shows "Asking…" until the answer comes,
/// "Plugin missing" without a native side ([`PluginError::Missing`]), and "Unknown" after any other
/// failure. Removing the badge cancels the call. The app keeps the model, so a later badge shows it
/// at once.
///
/// A screen reader reads the label "Device" with the state as its value, and announces the answer.
pub fn device_badge() -> DeviceBadge {
    DeviceBadge
}

/// The model, kept for the whole app. The type is private, so no other crate can reach it through
/// `app_local`.
#[derive(Default)]
struct KnownModel(RefCell<Option<String>>);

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
        // Made while building, so the call ends with the badge.
        let _call = known.is_none().then(|| {
            framebind_plugin_demo::device_info(move |reply| {
                state.set(match reply {
                    Ok(info) => {
                        // The reply runs in the same app, so this is the same `KnownModel`.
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
        // The visible line holds the label too, so the value is the state alone.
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
