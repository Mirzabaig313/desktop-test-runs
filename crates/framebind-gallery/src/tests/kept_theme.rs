//! The kept theme choice: a second start shows what the first one chose, a start with no folder or on
//! a lab screen keeps nothing and says so, and a damaged or a newer file does no harm.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use accesskit::Role;
use framebind_core::{AppFolders, HostValues, View};
use framebind_settings::Settings;
use framebind_test::{Finder, TestApp};

use super::accessibility::{wait_until_changed, wake_channel};
use crate::kept_theme::KeptTheme;
use crate::{LabStart, ThemeMode, gallery, probe};

const KEPT: &str = "Kept for the next start, in a plain file of this app";

/// The app's folders under a temporary folder of the test's own, which goes with it.
struct Folders(PathBuf);

impl Folders {
    fn new(test: &str) -> Folders {
        let name = format!("framebind-gallery-{}-{test}", std::process::id());
        let base = std::env::temp_dir().join(name);
        std::fs::create_dir_all(base.join("no_backup")).expect("a temporary folder");
        Folders(base)
    }

    fn values(&self) -> HostValues {
        let folders = AppFolders::new(
            self.0.join("files"),
            self.0.join("cache"),
            self.0.join("no_backup"),
        );
        HostValues::new().with_folders(folders.expect("absolute folders"))
    }

    fn settings_folder(&self) -> PathBuf {
        self.0.join("no_backup").join("framebind-settings")
    }

    /// Waits until what the app changed is on the disk.
    fn saved(&self) {
        let settings = Settings::open_in(&self.settings_folder(), "gallery").expect("the file");
        settings.flush().expect("a save");
    }

    fn write_file(&self, bytes: &[u8]) {
        let folder = self.settings_folder();
        std::fs::create_dir_all(&folder).expect("the settings folder");
        // The crate refuses a folder of another user's, not one with this mode.
        std::fs::write(folder.join("gallery.settings"), bytes).expect("a file");
    }

    fn file(&self) -> Vec<u8> {
        std::fs::read(self.settings_folder().join("gallery.settings")).expect("a file")
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        // A failed test may have made none of it.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start<V: View>(folders: &Folders, root: impl FnOnce() -> V) -> TestApp {
    let mut app = TestApp::with_host_values(folders.values(), root);
    app.settle();
    app
}

fn theme(app: &mut TestApp) -> ThemeMode {
    let g = probe().expect("the gallery is built");
    app.update(|| g.theme_mode())
}

fn kept_line(app: &mut TestApp) -> &'static str {
    let g = probe().expect("the gallery is built");
    app.update(|| g.kept_theme.line())
}

/// The line once the save it speaks of has ended.
fn saved_line(app: &mut TestApp, woken: &Receiver<()>) -> String {
    wait_until_changed(app, woken, "Saving the choice", |app| {
        kept_line(app).to_owned()
    })
}

/// Chooses `name` with the home screen's control, as a screen reader does.
fn choose(app: &mut TestApp, name: &str) {
    app.accessibility_click(&Finder::label(name).and_role(Role::RadioButton));
    app.settle();
}

#[test]
fn a_second_start_shows_the_chosen_theme() {
    let folders = Folders::new("second-start");
    let mut app = start(&folders, gallery);
    assert_eq!(theme(&mut app), ThemeMode::System);
    assert!(
        !folders.settings_folder().exists(),
        "a start writes nothing"
    );
    for (name, mode) in [
        ("Dark", ThemeMode::Dark),
        ("Light", ThemeMode::Light),
        ("System", ThemeMode::System),
    ] {
        let woken = wake_channel(&mut app);
        choose(&mut app, name);
        assert_eq!(saved_line(&mut app, &woken), KEPT);
        drop(app);
        app = start(&folders, gallery);
        assert_eq!(theme(&mut app), mode, "{name}");
    }
}

#[test]
fn without_folders_nothing_is_kept() {
    let mut app = TestApp::new(gallery);
    app.settle();
    choose(&mut app, "Dark");
    assert_eq!(theme(&mut app), ThemeMode::Dark, "the choice still works");
    assert_eq!(
        kept_line(&mut app),
        "Nothing is kept: the system gave this app no folder"
    );
}

#[test]
fn a_lab_start_reads_and_keeps_nothing() {
    let folders = Folders::new("lab-start");
    let mut app = start(&folders, gallery);
    choose(&mut app, "Dark");
    folders.saved();
    drop(app);
    let before = folders.file();
    let mut app = start(&folders, || LabStart::Text.root());
    assert_eq!(theme(&mut app), ThemeMode::System);
    let g = probe().expect("the gallery is built");
    app.update(|| g.choose_theme(1));
    assert_eq!(theme(&mut app), ThemeMode::Light);
    assert_eq!(kept_line(&mut app), "Nothing is kept in a lab start");
    assert_eq!(folders.file(), before);
}

#[test]
fn a_damaged_file_is_started_again() {
    let folders = Folders::new("damaged");
    folders.write_file(b"no settings");
    let mut app = start(&folders, gallery);
    assert_eq!(theme(&mut app), ThemeMode::System);
    choose(&mut app, "Dark");
    folders.saved();
    drop(app);
    let mut app = start(&folders, gallery);
    assert_eq!(theme(&mut app), ThemeMode::Dark);
}

#[test]
fn a_newer_versions_file_stays_as_it_is() {
    // The version-two line of the settings crate's file vectors.
    let newer = [0x46, 0x42, 0x53, 0x02, 0x00, 0x00];
    let folders = Folders::new("newer");
    folders.write_file(&newer);
    let mut app = start(&folders, gallery);
    choose(&mut app, "Dark");
    assert_eq!(
        kept_line(&mut app),
        "Nothing is kept: a newer version of the gallery wrote the file"
    );
    drop(app);
    assert_eq!(folders.file(), newer);
}

#[test]
fn a_word_no_version_wrote_is_no_choice() {
    let folders = Folders::new("unknown-word");
    let settings = Settings::open_in(&folders.settings_folder(), "gallery").expect("no file yet");
    settings.set_text("theme", "purple").expect("a setting");
    let mut app = start(&folders, gallery);
    assert_eq!(theme(&mut app), ThemeMode::System);
    let choice = app.update(|| KeptTheme::open().choice());
    assert_eq!(choice, None);
}

#[test]
fn a_failed_save_says_so_and_a_good_one_after_it() {
    let folders = Folders::new("failed-save");
    let mut app = start(&folders, gallery);
    assert_eq!(
        kept_line(&mut app),
        "A choice is kept for the next start, in a plain file of this app"
    );
    // A folder that holds something, in the file's place: no file can be renamed over it.
    let in_the_way = folders.settings_folder().join("gallery.settings");
    std::fs::create_dir_all(in_the_way.join("inside")).expect("a folder");
    let woken = wake_channel(&mut app);
    choose(&mut app, "Dark");
    assert_eq!(
        saved_line(&mut app, &woken),
        "Not kept: the choice could not be saved"
    );
    std::fs::remove_dir_all(&in_the_way).expect("the folder goes");
    choose(&mut app, "Light");
    assert_eq!(saved_line(&mut app, &woken), KEPT);
    drop(app);
    let mut app = start(&folders, gallery);
    assert_eq!(theme(&mut app), ThemeMode::Light);
}
