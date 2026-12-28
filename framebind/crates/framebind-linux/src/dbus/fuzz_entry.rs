//! The entry for the `host_bus_message` fuzz target in `fuzz/`: the host's readers of the desktop's
//! settings, the power saver and the session's lock. The module exists only when cargo-fuzz builds
//! with `--cfg fuzzing`, so the stable build never sees it.

use std::sync::Arc;

use framebind_portal::fuzz_entry::{INTERFACE, Input, MEMBER, METHOD_RETURN, PATH, SIGNAL};
use zbus::message::Message;

use super::portal::{power_profile_changed, read_all_reply, read_reply, setting_changed};
use super::session::session_signal;
use super::settings::{PORTAL_KEYS, POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED};
use super::{Client, REFUSED_LINE, SettingsSlot};

/// The forms: every setting at once, one value, a changed setting, changed properties, and a body
/// of a form that nobody asks for.
const SIGNATURES: [&str; 5] = ["a{sa{sv}}", "v", "ssv", "sa{sv}as", "s"];
const CHANGED_PROPERTIES: usize = 3;

/// Reads `bytes` as each answer and each signal that the host takes from the settings portal, the
/// power profile portal and `systemd-logind`, in the form that the first byte chooses.
/// `fuzz/seed-bus-messages.sh` writes the seeds.
///
/// The log gets the fixed line of a refused value and nothing else, and the settings stay in their
/// ranges. Only a change of the hint tells of a lock by it.
pub fn host_bus_message(bytes: &[u8]) {
    let Some(input) = Input::new(bytes, &SIGNATURES) else {
        return;
    };
    if let Some(answer) = input.message(METHOD_RETURN, &[]) {
        with_client(|client| read_all_reply(&answer, client));
        let power = (POWER_PROFILE_MONITOR, POWER_SAVER_ENABLED);
        for (namespace, key) in PORTAL_KEYS.into_iter().chain([power]) {
            with_client(|client| read_reply(&answer, namespace, key, client));
        }
    }
    let signal = |member| {
        let fields = [
            (PATH, "/org/freedesktop/login1/session/_31"),
            (INTERFACE, "org.example.Interface"),
            (MEMBER, member),
        ];
        input.message(SIGNAL, &fields)
    };
    if let Some(changed) = signal("SettingChanged") {
        with_client(|client| setting_changed(&changed, client));
        assert_eq!(session_signal(&changed), None);
    }
    if let Some(changed) = signal("PropertiesChanged") {
        with_client(|client| power_profile_changed(&changed, client));
        if let Some((_, by_hint)) = session_signal(&changed) {
            assert!(by_hint && input.shape == CHANGED_PROPERTIES);
        }
    }
    let word = |member| {
        signal(member)
            .as_ref()
            .and_then(|word: &Message| session_signal(word))
    };
    assert!(matches!(word("Lock"), None | Some((true, false))));
    assert!(matches!(word("Unlock"), None | Some((false, false))));
}

/// Has `read` hand what it finds to a client of its own.
fn with_client(read: impl FnOnce(&Client)) {
    let slot = SettingsSlot::new(Arc::new(|| {}));
    // A panic that the client's guard caught would be another line.
    let errors = |line: &str| assert_eq!(line, REFUSED_LINE);
    read(&Client::new(Arc::clone(&slot), Arc::new(errors)));
    if let Some(settings) = slot.take() {
        settings.assert_in_range();
    }
    assert_eq!(slot.take_session_lock(), None);
}
