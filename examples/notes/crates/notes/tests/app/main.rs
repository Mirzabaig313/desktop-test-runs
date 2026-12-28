//! The whole app, driven without a device: the files are real, the secure store is in memory.

mod notes_and_files;
mod passwords;
mod support;

use framebind_core::BackEvent;
use framebind_plugin_secure_store::platform::Readers;
use framebind_test::accesskit::Role;
use framebind_test::{Finder, TestApp};

use support::{FakeStore, Folder, Screen};

const PASSWORD: &str = "blue-kettle-42";
const ONLY_THE_APP: &str = "In the system's secure storage. Only this app can read it there.";
const NOT_HERE: &str = "A password cannot be kept here, since your notes are not saved.";

fn phone_store() -> FakeStore {
    FakeStore::new(Readers::ThisApp)
}

/// Writes a note and stays in its editor.
fn write_note(screen: &mut Screen, title: &str, text: &str) {
    screen.press("New note");
    screen.type_into("Title", title);
    screen.type_into("Text", text);
}

fn go_back(screen: &mut Screen) {
    assert!(screen.app.app_mut().back(BackEvent::Invoked));
    screen.app.settle();
}

/// A note with a stored password, open in its editor.
fn note_with_password(folder: &Folder, store: &FakeStore) -> Screen {
    let mut screen = Screen::open(Some(folder), store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    screen.press("Save password");
    screen.wait_for(ONLY_THE_APP);
    screen
}

fn button(label: &str) -> Finder {
    Finder::label(label).and_role(Role::Button)
}

fn is_enabled(app: &mut TestApp, label: &str) -> bool {
    app.nodes(&button(label)).iter().any(|node| !node.disabled)
}
