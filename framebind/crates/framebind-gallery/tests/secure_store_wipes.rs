//! The Secure store card leaves its value in no freed block: the value is stored, read back into the
//! masked field, taken off the screen and dropped with the app, and no block that any thread frees
//! meanwhile holds it. The spy allocator is this binary's global allocator, so it is its own test
//! binary, and the card is reached as a person reaches it, through the whole gallery.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accesskit::Role;
use framebind_core::plugin::{PluginError, TestNative, Writer};
use framebind_gallery::gallery;
use framebind_test::free_spy::{FreeSpy, watch_every_thread};
use framebind_test::{Finder, TestApp, TestAppConfig};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The value the card stores: a `'static` literal here as there, so its heap copies are the app's.
const VALUE: &str = "made-up value 4711";

const CHANNEL: &str = "framebind.secure_store";
const PUT: u32 = 1;
const GET: u32 = 2;
const SECURITY: u32 = 5;

/// How long a test waits for a worker before it fails instead of hanging.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// A platform half that has the value.
fn answer(method: u32) -> Result<Vec<u8>, PluginError> {
    match method {
        PUT => Ok(vec![1]),
        GET => {
            let mut w = Writer::sensitive();
            w.u8(1).u8(1).bytes(VALUE.as_bytes());
            Ok(w.finish())
        }
        SECURITY => Ok(vec![1, 1, 2]),
        _ => Err(PluginError::UnknownMethod),
    }
}

/// The gallery on a screen so tall that the whole Plugins page is in the accessibility tree, with
/// that page open.
fn plugins_page() -> (TestApp, Arc<TestNative>, Receiver<()>) {
    let config = TestAppConfig {
        height_px: 30_000,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, gallery);
    let native = app.install_native(|native| {
        native.answer(CHANNEL, |method, _| answer(method));
    });
    let (tx, woken) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        let tx = tx.lock().unwrap_or_else(PoisonError::into_inner);
        // The test may have failed and dropped the receiver.
        let _ = tx.send(());
    }));
    app.settle();
    let row = Finder::label("Plugins").and_role(Role::ListItem);
    app.accessibility_click(&row);
    app.settle();
    (app, native, woken)
}

/// Presses `button`, then waits until the card's result line reads `result`.
fn press(app: &mut TestApp, woken: &Receiver<()>, button: &str, result: &str) {
    app.accessibility_click(&Finder::label(button).and_role(Role::Button));
    let line = Finder::label("Secure store result").and_role(Role::Label);
    loop {
        app.settle();
        if app.value_of(&line).as_deref() == Some(result) {
            return;
        }
        woken.recv_timeout(HANG_GUARD).expect("the store answers");
    }
}

#[test]
fn no_freed_block_holds_the_stored_value() {
    let (mut app, native, woken) = plugins_page();
    let read_back = Finder::label("Value read back").and_role(Role::PasswordInput);
    let ((), freed) = watch_every_thread(VALUE, move || {
        press(&mut app, &woken, "Store the value", "Stored");
        press(
            &mut app,
            &woken,
            "Read it back",
            "Read back, as it was stored",
        );
        assert!(app.shows(&read_back), "the masked field");
        // The next press wipes the field's value, and a second read leaves one for the app's end.
        press(&mut app, &woken, "Store the value", "Stored");
        assert!(!app.shows(&read_back));
        press(
            &mut app,
            &woken,
            "Read it back",
            "Read back, as it was stored",
        );
        drop(app);
        drop(native);
    });
    assert_eq!(freed, 0);
}
