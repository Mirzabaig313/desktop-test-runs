//! What the `app_call` fuzz target runs: the reader of a call to the app's name on the session bus.

use framebind_plugin_notifications::MAX_NOTIFICATIONS;
use framebind_portal::fuzz_entry::{INTERFACE, Input, MEMBER, METHOD_CALL, PATH};
use framebind_portal::{MAX_ACTIVATION_TOKEN_BYTES, keep_activation_token, take_activation_token};

use super::call::{AppCall, MAX_CALL_BYTES, read_call};

/// Reads `bytes` as the body of a call of each method that a desktop makes, in the form that the
/// first byte chooses. `fuzz/seed-bus-messages.sh` writes the seeds.
///
/// A tap has an id in range and is an `ActivateAction` of the right form; `Open` is refused. The host
/// gets a token as it came or none, and it is short and printable.
pub fn app_call(bytes: &[u8]) {
    const APP_PATH: &str = "/com/example/app";
    let Some(input) = Input::new(bytes, &["sava{sv}", "a{sv}", "asa{sv}", "sava{ss}"]) else {
        return;
    };
    for member in ["ActivateAction", "Activate", "Open"] {
        let fields = [
            (PATH, APP_PATH),
            (INTERFACE, "org.freedesktop.Application"),
            (MEMBER, member),
        ];
        let Some(message) = input.message(METHOD_CALL, &fields) else {
            return;
        };
        assert_eq!(read_call(&message, "/com/example/other"), None);
        match read_call(&message, APP_PATH) {
            None => {}
            Some(AppCall::Opened) => assert_eq!((member, input.shape), ("Activate", 1)),
            Some(AppCall::Tap { target, token }) => {
                assert_eq!((member, input.shape), ("ActivateAction", 0));
                assert!(input.body.len() <= MAX_CALL_BYTES);
                assert!(target.0 < MAX_NOTIFICATIONS);
                let is_kept = token.as_deref().is_some_and(keep_activation_token);
                let given = take_activation_token();
                assert_eq!(given, token.filter(|_| is_kept));
                assert!(given.is_none_or(|given| {
                    (1..=MAX_ACTIVATION_TOKEN_BYTES).contains(&given.len())
                        && !given.contains(|c: char| !c.is_ascii() || c.is_control())
                }));
            }
        }
    }
}
