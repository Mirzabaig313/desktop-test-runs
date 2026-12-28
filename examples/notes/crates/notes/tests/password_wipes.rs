//! A typed password is in no block of memory that the app frees. The allocator that checks this
//! serves the whole program, so the test has a program of its own.

use std::time::{Duration, Instant};

use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_test::accesskit::Role;
use framebind_test::free_spy::{FreeSpy, watch_every_thread};
use framebind_test::{Finder, TestApp, TestAppConfig};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// A literal, so that every copy on the heap is the app's.
const PASSWORD: &str = "blue-kettle-42";

/// Presses `label` as soon as it can be pressed, since files are read and written in between.
fn press(app: &mut TestApp, label: &str) {
    let button = Finder::label(label).and_role(Role::Button);
    let start = Instant::now();
    loop {
        app.settle();
        if app.nodes(&button).iter().any(|node| !node.disabled) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no {label}");
        std::thread::sleep(Duration::from_millis(1));
    }
    app.accessibility_click(&button);
    app.settle();
}

#[test]
fn no_freed_block_holds_a_typed_password() {
    let folder = std::env::temp_dir().join(format!("framebind-notes-wipes-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("the test's folder is made");
    let config = TestAppConfig {
        height_px: 4_000,
        ..TestAppConfig::default()
    };
    let own = folder.clone();
    let mut app = TestApp::from_config(config, move || notes::app_in(Some(own)));
    press(&mut app, "New note");
    let ((), freed) = watch_every_thread(PASSWORD, move || {
        app.tap(&Finder::label("Password").and_role(Role::PasswordInput));
        app.settle();
        for letter in PASSWORD.chars() {
            let key = KeyEvent::new(Key::Char(letter), Modifiers::default());
            assert!(app.app_mut().key_event(key), "the field takes a letter");
        }
        // No secure store is installed, so the copies for it are made and refused.
        press(&mut app, "Save password");
        press(&mut app, "Save password");
        drop(app);
    });
    let _ = std::fs::remove_dir_all(folder);
    assert_eq!(freed, 0);
}
