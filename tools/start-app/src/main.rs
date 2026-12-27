//! The app, as anyone writes one: an `app!` line with a window, an app id, and the desktop halves of
//! the notifications and the secure store. It writes down what it is told, and does what a file in
//! the notes' folder asks: `show-<process>`, `clear-<process>`, `store-<process>`, `empty-<process>`.
//! It ends when its window is closed.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::thread;
use std::time::Duration;

use framebind_core::plugin::CancelToken;
use framebind_core::{BuildCx, View, app_folders, spawn, ui_channel};
use framebind_plugin_notifications::{Notification, NotificationId, Place, clear, on_tap, show};
use framebind_plugin_secure_store::SecureStore;
use framebind_settings::Settings;
use start_app::{APP_ID, HEADLINE, MAX_LIFE_S, NOTIFICATION, PLACE, TITLE, folder};

const COMMANDS: [&str; 4] = ["show", "clear", "store", "empty"];

/// The secret's name and bytes. The bytes are made up.
const SECRET: (&str, &[u8]) = ("test-token", b"made up for this test");

fn note(line: &str) {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder().join("notes.txt"));
    // In one write, so that the lines of two copies do not mix.
    let written = file.and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()));
    written.expect("a note");
}

/// Hands each command in the folder to `run`, once, until the process ends.
fn watch(run: impl Fn(&'static str) + Send + 'static) {
    let pid = std::process::id();
    thread::spawn(move || {
        loop {
            for command in COMMANDS {
                if fs::remove_file(folder().join(format!("{command}-{pid}"))).is_ok() {
                    run(command);
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
}

/// A setting and a secret, both kept and read back.
fn keep(settings: &Settings, store: &SecureStore) -> Result<(), String> {
    let cancel = CancelToken::new();
    let (name, bytes) = SECRET;
    settings
        .set_bool("kept", true)
        .map_err(|e| format!("set: {e:?}"))?;
    settings.flush().map_err(|e| format!("flush: {e:?}"))?;
    store
        .put(name, bytes, &cancel)
        .map_err(|e| format!("put: {e:?}"))?;
    let read = store
        .get(name, &cancel)
        .map_err(|e| format!("get: {e:?}"))?;
    match read {
        Some(secret) if secret.expose() == bytes => Ok(()),
        Some(_) => Err("another secret".to_owned()),
        None => Err("no secret".to_owned()),
    }
}

/// The store emptied.
fn empty(store: &SecureStore) -> Result<(), String> {
    let cancel = CancelToken::new();
    store.clear(&cancel).map_err(|e| format!("clear: {e:?}"))?;
    let read = store
        .get(SECRET.0, &cancel)
        .map_err(|e| format!("get: {e:?}"))?;
    if read.is_none() {
        Ok(())
    } else {
        Err("the secret is still there".to_owned())
    }
}

fn root() -> impl View {
    let pid = std::process::id();
    let for_a_click = std::env::args().any(|argument| argument == "-Embedding");
    note(&format!(
        "start {pid} {}",
        if for_a_click {
            "for-a-click"
        } else {
            "by-hand"
        }
    ));
    note(&format!(
        "folders {pid} {}",
        if app_folders().is_some() {
            "given"
        } else {
            "none"
        }
    ));
    let settings = Settings::open("app");
    let kept = settings.as_ref().map(|settings| settings.bool("kept"));
    note(&format!("settings {pid} {kept:?}"));
    on_tap(move |tap| {
        note(&format!(
            "tap {pid} {} {}",
            tap.id.number(),
            tap.place.number()
        ))
    });

    let settings = settings.ok();
    let store = SecureStore::any_strength();
    let commands = ui_channel(move |command: &'static str| match command {
        "show" => {
            let notification = Notification::fixed(HEADLINE).place(Place::new(PLACE));
            show(
                NotificationId::new(NOTIFICATION),
                notification,
                move |result| {
                    note(&format!("shown {pid} {result:?}"));
                },
            );
        }
        "clear" => clear(move |result| note(&format!("cleared {pid} {result:?}"))),
        _ => {
            let (settings, store) = (settings.clone(), store.clone());
            let work = move || match (command, settings) {
                ("store", Some(settings)) => keep(&settings, &store),
                ("store", None) => Err("no settings".to_owned()),
                _ => empty(&store),
            };
            spawn(work, move |result| {
                note(&format!("{command} {pid} {result:?}"))
            });
        }
    });
    watch(move |command| {
        let _ = commands.send(command);
    });
    // The process's end whatever hangs, with a code that no other end has.
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(MAX_LIFE_S));
        note(&format!("late {pid}"));
        std::process::exit(9);
    });
    |cx: &mut BuildCx| cx.element()
}

framebind_desktop::app!(|| {
    use framebind_desktop::{AppConfig, WindowIdentity};
    use framebind_plugin_notifications_desktop::NotificationsHalf;
    use framebind_plugin_secure_store_desktop::SecureStoreHalf;

    AppConfig::new(root)
        .with_window_identity(WindowIdentity::new(TITLE, APP_ID))
        .platform_half(NotificationsHalf::new())
        .platform_half(SecureStoreHalf::new(APP_ID).expect("an app id"))
});
