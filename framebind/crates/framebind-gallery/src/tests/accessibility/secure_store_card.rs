//! The Secure store card, driven through `TestApp` with a small store in `TestNative` as the
//! platform half of `framebind.secure_store`: what each button asks, the value masked until the eye
//! is pressed, another program's value never shown, each refusal in words, and rest. That no freed
//! block holds the value is in `tests/secure_store_wipes.rs`, a test binary with an allocator of its
//! own.

use std::sync::{Arc, Mutex, PoisonError};

use accesskit::Role;
use std::cell::Cell;
use std::rc::Rc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative, Writer};
use framebind_core::{Signal, View, signal};
use framebind_plugin_secure_store::SecureStoreError;
use framebind_plugin_secure_store::platform::{
    CLEAR, DELETE, ErrorCode, GET, PUT, SECURITY, UNLOCK,
};
use framebind_test::{Finder, TestApp};
use framebind_widgets::{SPACE, column, show_when};

use super::https_card::{wait_until_changed, wake_channel};
use super::{holding, line_text, plugin_calls, press_button};
use crate::plugins::WAITING;
use crate::plugins::secure_store::{Asked, SAMPLE, refusal_words, secure_store_card};

const CHANNEL: &str = "framebind.secure_store";
const RESULT: &str = "Secure store result";
const PROTECTION: &str = "Secure store protection";

/// What a request's second byte asks for.
const APP_ONLY: u8 = 1;
const IN_HARDWARE: u8 = 2;

/// The reply of `security`: the version, who can read it, and what holds the key.
const THIS_APP_IN_THE_PROCESSOR: [u8; 3] = [1, 1, 2];
const ANY_PROGRAM_UNKNOWN: [u8; 3] = [1, 2, 7];

/// What the platform half keeps, and how it answers.
struct Half {
    kept: Option<Vec<u8>>,
    /// Every call but `security` answers it, when there is one.
    refusal: Option<PluginError>,
    security: [u8; 3],
}

type Shared = Arc<Mutex<Half>>;

fn set(half: &Shared, change: impl FnOnce(&mut Half)) {
    change(&mut half.lock().unwrap_or_else(PoisonError::into_inner));
}

fn refused(code: ErrorCode) -> PluginError {
    PluginError::Plugin {
        code: code.code(),
        message: "words of the half".to_owned(),
    }
}

/// The reply to one call, in the layouts of `plugins/secure-store/wire-vectors.txt`.
fn reply(half: &mut Half, method: u32, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
    if method == SECURITY {
        return Ok(half.security.to_vec());
    }
    if let Some(error) = &half.refusal {
        return Err(error.clone());
    }
    Ok(match method {
        PUT => {
            // The version, the switches, the name and the secret, each with its length.
            let secret_at = 2 + 4 + "gallery-sample".len() + 4;
            half.kept = Some(payload[secret_at..].to_vec());
            vec![1]
        }
        GET => match &half.kept {
            None => vec![1, 0],
            Some(secret) => {
                let mut w = Writer::sensitive();
                w.u8(1).u8(1).bytes(secret);
                w.finish()
            }
        },
        DELETE => vec![1, u8::from(half.kept.take().is_some())],
        CLEAR => {
            half.kept = None;
            vec![1]
        }
        UNLOCK => vec![1],
        other => panic!("no method {other}"),
    })
}

/// The card alone over an empty store that this app alone can read.
fn card_app() -> (TestApp, Arc<TestNative>, Shared) {
    let half = Arc::new(Mutex::new(Half {
        kept: None,
        refusal: None,
        security: THIS_APP_IN_THE_PROCESSOR,
    }));
    let answering = Arc::clone(&half);
    let (mut app, native) = TestApp::with_native(
        || column((secure_store_card(),)).padding(SPACE.l),
        move |native| {
            native.answer(CHANNEL, move |method, payload| {
                let mut half = answering.lock().unwrap_or_else(PoisonError::into_inner);
                reply(&mut half, method, payload)
            });
        },
    );
    app.settle();
    assert!(plugin_calls(&native).is_empty(), "nothing before a tap");
    (app, native, half)
}

/// Presses `button`, waits for the store's answer and gives the result line.
fn press(app: &mut TestApp, button: &str) -> String {
    let woken = wake_channel(app);
    press_button(app, button);
    let result = wait_until_changed(app, &woken, WAITING, |app| line_text(app, RESULT));
    app.settle();
    result
}

fn choose(app: &mut TestApp, name: &str) {
    app.accessibility_click(&Finder::label(name).and_role(Role::RadioButton));
    app.settle();
}

fn masked_value() -> Finder {
    Finder::label("Value read back").and_role(Role::PasswordInput)
}

#[test]
fn the_value_is_masked_until_the_eye_is_pressed() {
    let (mut app, _native, half) = card_app();
    assert_eq!(
        press(&mut app, "Read it back"),
        "The store that answers now has no such value"
    );
    assert_eq!(press(&mut app, "Store the value"), "Stored");
    set(&half, |half| {
        assert_eq!(half.kept.as_deref(), Some(SAMPLE.as_bytes()));
    });
    assert!(!app.shows(&masked_value()), "a store shows no value");
    assert_eq!(
        press(&mut app, "Read it back"),
        "Read back, as it was stored"
    );
    let bullets = "•".repeat(SAMPLE.chars().count());
    assert_eq!(app.value_of(&masked_value()), Some(bullets));
    assert!(holding(app.tree(), SAMPLE).is_empty(), "bullets only");
    app.assert_at_rest();

    press_button(&mut app, "Show the value");
    let shown = Finder::label("Value read back").and_role(Role::TextInput);
    assert_eq!(app.value_of(&shown).as_deref(), Some(SAMPLE));

    // The next press takes it off the screen, whatever the store answers.
    assert_eq!(press(&mut app, "Delete it"), "Deleted");
    assert!(!app.shows(&shown) && !app.shows(&masked_value()));
    assert!(holding(app.tree(), SAMPLE).is_empty());
    assert_eq!(press(&mut app, "Delete it"), "Nothing was stored");
}

#[test]
fn clear_and_unlock_say_what_they_did() {
    let (mut app, _native, half) = card_app();
    press(&mut app, "Store the value");
    assert_eq!(press(&mut app, "Clear the store"), "The store is empty");
    set(&half, |half| assert!(half.kept.is_none()));
    assert_eq!(press(&mut app, "Unlock the store"), "The store is open");
}

#[test]
fn the_strength_starts_at_this_app_only() {
    let (mut app, native, _half) = card_app();
    for (choice, switches) in [
        (None, APP_ONLY),
        (Some("Any"), 0),
        (Some("Chip"), IN_HARDWARE),
        (Some("App"), APP_ONLY),
    ] {
        if let Some(choice) = choice {
            choose(&mut app, choice);
        }
        press(&mut app, "Store the value");
        let calls = plugin_calls(&native);
        let methods: Vec<u32> = calls.iter().map(|c| c.method).collect();
        assert_eq!(methods, [PUT, SECURITY]);
        for call in &calls {
            assert_eq!(call.channel, CHANNEL);
            assert!(call.sensitive);
            assert_eq!(call.payload[1], switches, "{choice:?}");
        }
    }
}

#[test]
fn another_programs_value_is_never_shown() {
    let (mut app, _native, half) = card_app();
    set(&half, |half| {
        half.kept = Some(b"planted by another".to_vec());
        half.security = ANY_PROGRAM_UNKNOWN;
    });
    assert_eq!(
        press(&mut app, "Read it back"),
        "Not shown: what is stored is not this card's value"
    );
    assert!(!app.shows(&masked_value()));
    assert!(holding(app.tree(), "planted").is_empty());
}

#[test]
fn the_card_says_who_can_read_it() {
    let (mut app, _native, half) = card_app();
    for (security, words) in [
        (
            THIS_APP_IN_THE_PROCESSOR,
            "Only this app can read it. Its key is in the protected part of the processor.",
        ),
        (
            [1, 1, 1],
            "Only this app can read it. Its key is in the phone's security chip.",
        ),
        (
            [1, 1, 3],
            "Only this app can read it. Its key is in the Secure Enclave.",
        ),
        (
            [1, 1, 5],
            "Only this app can read it. Its key is held by software of the system.",
        ),
        (
            [1, 1, 8],
            "Only this app can read it. There is no key: the first value stored makes it.",
        ),
        (
            [1, 2, 4],
            "Any program that you run can read and replace it. Its key is in the PC's security chip.",
        ),
        (
            [1, 2, 6],
            "Any program that you run can read and replace it. Its key comes from your sign-in \
             password.",
        ),
        (
            ANY_PROGRAM_UNKNOWN,
            "Any program that you run can read and replace it. The system does not say where its \
             key is.",
        ),
    ] {
        set(&half, |half| half.security = security);
        assert_eq!(press(&mut app, "Who can read it?"), "The store answered");
        assert_eq!(line_text(&mut app, PROTECTION), words);
    }
}

/// A refusal that every platform half can answer, and what the card says.
const REFUSALS: [(ErrorCode, &str); 9] = [
    (
        ErrorCode::TooWeak,
        "Refused: other programs of yours could read it here, so nothing was stored or read",
    ),
    (
        ErrorCode::NoHardware,
        "Refused: no hardware of this device can hold the key, so nothing was stored or read",
    ),
    (
        ErrorCode::KeyLost,
        "The key cannot be used, so the value cannot be read. Nothing was deleted",
    ),
    (
        ErrorCode::Corrupt,
        "The stored value is damaged. Nothing was deleted",
    ),
    (
        ErrorCode::Locked,
        "The store is locked. Unlock it, or the device, and try again",
    ),
    (
        ErrorCode::NotSigned,
        "This build is not signed with a provisioning profile, so it has no keychain",
    ),
    (ErrorCode::Refused, "You did not unlock the store"),
    (ErrorCode::Unavailable, "No secure store answers here now"),
    (
        ErrorCode::Busy,
        "An earlier call still runs. Try again in a moment",
    ),
];

#[test]
fn a_refused_store_says_why() {
    let (mut app, native, half) = card_app();
    press(&mut app, "Store the value");
    for (code, words) in REFUSALS {
        set(&half, |half| half.refusal = Some(refused(code)));
        assert_eq!(press(&mut app, "Read it back"), words, "{code:?}");
        assert!(!app.shows(&masked_value()), "{code:?}: no value");
        assert!(holding(app.tree(), "words of the half").is_empty());
    }
    assert!(!plugin_calls(&native).is_empty());
    set(&half, |half| {
        assert!(half.kept.is_some(), "no refusal deletes the value");
        half.refusal = None;
    });
    assert_eq!(
        press(&mut app, "Read it back"),
        "Read back, as it was stored"
    );
}

#[test]
fn no_hardware_keeps_nothing() {
    let (mut app, native, half) = card_app();
    set(&half, |half| {
        half.refusal = Some(refused(ErrorCode::NoHardware));
    });
    choose(&mut app, "Chip");
    assert_eq!(
        press(&mut app, "Store the value"),
        "Refused: no hardware of this device can hold the key, so nothing was stored or read"
    );
    set(&half, |half| assert!(half.kept.is_none()));
    let puts = plugin_calls(&native)
        .iter()
        .filter(|call| call.method == PUT)
        .count();
    assert_eq!(puts, 1, "no second try in a weaker store");
}

#[test]
fn too_weak_differs_by_what_was_asked() {
    let app_only = refusal_words(SecureStoreError::TooWeak, Asked::AppOnly);
    let in_hardware = refusal_words(SecureStoreError::TooWeak, Asked::InHardware);
    assert_ne!(app_only, in_hardware);
    assert_eq!(
        in_hardware,
        "Refused: it is kept in a weaker way than you asked for"
    );
}

#[test]
fn without_a_half_the_card_says_so() {
    let mut app = TestApp::new(|| column((secure_store_card(),)).padding(SPACE.l));
    assert_eq!(
        press(&mut app, "Store the value"),
        "No secure store answers here now"
    );
    assert_eq!(
        line_text(&mut app, PROTECTION),
        "Not known. No secure store answers here now"
    );
    app.assert_at_rest();
}

#[test]
fn the_card_rests() {
    let (mut app, _native, _half) = card_app();
    app.assert_steady();
    press(&mut app, "Store the value");
    press(&mut app, "Read it back");
    app.assert_steady();
    app.assert_at_rest();
}

fn shown_value() -> Finder {
    Finder::label("Value read back").and_role(Role::TextInput)
}

/// The caret and the selection are in the value's own buffer, so a touch writes it.
#[test]
fn a_touch_on_the_shown_value_keeps_it_shown() {
    let (mut app, _native, _half) = card_app();
    press(&mut app, "Store the value");
    press(&mut app, "Read it back");
    let field = app.node(&masked_value()).id;
    app.accessibility_click(&masked_value());
    app.settle();
    assert_eq!(
        app.node(&masked_value()).id,
        field,
        "a click keeps the field"
    );
    press_button(&mut app, "Show the value");
    app.double_tap(&shown_value());
    app.settle();
    assert_eq!(app.node(&shown_value()).id, field, "a double tap keeps it");
    assert_eq!(app.value_of(&shown_value()).as_deref(), Some(SAMPLE));
}

/// The card over a half that answers nothing by itself, shown while the signal is true. The receiver
/// gets one message for each one the half gets.
fn held_card() -> (
    TestApp,
    Signal<bool>,
    Arc<TestNative>,
    std::sync::mpsc::Receiver<()>,
) {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let mut app = TestApp::new(move || {
        move |cx: &mut framebind_core::BuildCx| {
            let shown = signal(true);
            out.set(Some(shown));
            show_when(move || shown.get(), secure_store_card).build(cx)
        }
    });
    let shown = made.take().expect("the root's build ran");
    let (native, sent) = app.install_announcing_native(|_| {});
    (app, shown, native, sent)
}

/// Waits for the next call, and gives its id.
fn next_call(native: &TestNative, sent: &std::sync::mpsc::Receiver<()>, method: u32) -> u64 {
    for _ in 0..4 {
        sent.recv_timeout(std::time::Duration::from_secs(10))
            .expect("the call is sent");
        if let Some(call) = plugin_calls(native)
            .into_iter()
            .find(|c| c.method == method)
        {
            return call.id;
        }
    }
    panic!("no call of method {method}");
}

#[test]
fn a_second_press_takes_the_place_of_the_first() {
    let (mut app, _shown, native, sent) = held_card();
    let woken = wake_channel(&mut app);
    press_button(&mut app, "Store the value");
    let first = next_call(&native, &sent, PUT);
    press_button(&mut app, "Read it back");
    let second = next_call(&native, &sent, GET);
    let bridge = app.app().plugin_bridge();
    bridge.reply(first, Ok(vec![1]));
    app.settle();
    assert_eq!(
        line_text(&mut app, RESULT),
        WAITING,
        "the first is not told"
    );
    bridge.reply(second, Ok(vec![1, 0]));
    let security = next_call(&native, &sent, SECURITY);
    bridge.reply(security, Ok(THIS_APP_IN_THE_PROCESSOR.to_vec()));
    let result = wait_until_changed(&mut app, &woken, WAITING, |app| line_text(app, RESULT));
    assert_eq!(result, "The store that answers now has no such value");
}

#[test]
fn leaving_the_page_cancels_the_call() {
    let (mut app, shown, native, sent) = held_card();
    // The one call that has no limit of its own, at which a cancel goes out too.
    press_button(&mut app, "Unlock the store");
    let call = next_call(&native, &sent, UNLOCK);
    app.update(|| shown.set(false));
    app.settle();
    // The call's own thread sends the cancel, once it woke.
    let is_cancel = |m: &Outgoing| matches!(m, Outgoing::Cancel { id, .. } if *id == call);
    while !native.take().iter().any(is_cancel) {
        sent.recv_timeout(std::time::Duration::from_secs(10))
            .expect("the call ends with the page");
    }
    app.assert_at_rest();
}

#[test]
fn large_text_is_not_cut_in_either_theme() {
    let (mut app, _native, _half) = card_app();
    press(&mut app, "Who can read it?");
    super::assert_large_text_is_whole(&mut app, &Finder::label("App").and_role(Role::RadioButton));
}
