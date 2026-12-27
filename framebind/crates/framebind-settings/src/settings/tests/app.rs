//! [`Settings::open`] in an app: the folder, the root's build, and what the UI thread may do.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{AppFolders, BuildCx, HostValues, Role, Semantics};
use framebind_test::{Finder, TestApp};

use super::*;

/// The values of a host whose three folders are in `folder`.
fn host_values(folder: &Path) -> HostValues {
    let folders = AppFolders::new(
        folder.join("files"),
        folder.join("cache"),
        folder.join("no_backup"),
    );
    HostValues::new().with_folders(folders.expect("good paths"))
}

/// An app with folders in `folder`, and what `open` answered in its root's build.
fn app_with(
    folder: &Path,
    open: impl FnOnce() -> Result<Settings, SettingsError>,
) -> (TestApp, Result<Settings, SettingsError>) {
    let opened = Rc::new(RefCell::new(None));
    let out = Rc::clone(&opened);
    let app = TestApp::with_host_values(host_values(folder), move || {
        out.replace(Some(open()));
        |cx: &mut BuildCx| cx.element()
    });
    let opened = opened.take().expect("the root ran");
    (app, opened)
}

#[test]
fn open_reads_the_no_backup_folder() {
    let folder = TemporaryFolder::new();
    let settings_folder = folder.join("no_backup").join("framebind-settings");
    fs::create_dir_all(&settings_folder).expect("a folder");
    fs::write(settings_folder.join("app.settings"), ON_FILE).expect("a file");
    let (_app, opened) = app_with(&folder, || Settings::open("app"));
    assert_eq!(opened.expect("a good file").bool("on"), Some(true));
}

#[test]
fn open_without_folders_is_no_folders() {
    let opened = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&opened);
    let _app = TestApp::new(move || {
        out.borrow_mut().push(Settings::open("app").err());
        out.borrow_mut().push(Settings::open_empty("app").err());
        |cx: &mut BuildCx| cx.element()
    });
    let no_folders = Some(SettingsError::NoFolders);
    assert_eq!(opened.take(), [no_folders, no_folders]);
}

#[test]
fn settings_read_in_the_root_build() {
    let folder = TemporaryFolder::new();
    let settings_folder = folder.join("no_backup").join("framebind-settings");
    let before = Settings::open_in(&settings_folder, "app").expect("no file");
    before.set_text("greeting", "Good day").expect("room");
    flush(&before).expect("a save");
    join_savers(&before);
    let mut app = TestApp::with_host_values(host_values(&folder), || {
        let settings = Settings::open("app").expect("a good file");
        let greeting = settings.text("greeting").expect("it was saved");
        move |cx: &mut BuildCx| {
            let shown = cx.element();
            cx.bind_semantics(shown, move || Semantics {
                role: Role::Label,
                label: Some(greeting.clone()),
                ..Semantics::default()
            });
            shown
        }
    });
    assert!(app.shows(&Finder::label("Good day")));
}

#[test]
fn a_change_saves_once_off_the_ui_thread() {
    let folder = TemporaryFolder::new();
    let (mut app, opened) = app_with(&folder, || Settings::open("app"));
    let settings = opened.expect("no file");
    let writes = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&writes);
    settings.shared.file.on_step(move |step| {
        if step == Step::Renamed {
            let writer = thread::current();
            let name = writer.name().map(str::to_owned);
            seen.lock().expect("no panic").push((writer.id(), name));
        }
        Ok(())
    });
    app.update(|| settings.set_bool("on", true)).expect("room");
    join_savers(&settings);
    let writes = writes.lock().expect("no panic").clone();
    let [(writer, name)] = &writes[..] else {
        panic!("{} writes", writes.len());
    };
    assert_ne!(*writer, thread::current().id());
    assert_eq!(name.as_deref(), Some("framebind-settings"));
}

#[test]
fn the_ui_thread_does_not_wait_for_a_save() {
    let folder = TemporaryFolder::new();
    let (mut app, opened) = app_with(&folder, || Settings::open("app"));
    let settings = opened.expect("no file");
    let held = hold_writes(&settings);
    app.update(|| settings.set_i64("n", 1)).expect("room");
    held.reach();
    // Every call an app makes on the UI thread. One that waits for the write is let go by the
    // hook's own limit, and then `let_go` fails.
    app.update(|| {
        assert_eq!(settings.i64("n"), Some(1));
        settings.set_i64("n", 2).expect("room");
        settings.remove("n").expect("a good key");
        assert_eq!(settings.last_error(), None);
        assert!(format!("{settings:?}").contains("entries: 0"));
        let again = Settings::open("app").expect("it is open");
        again.set_i64("n", 3).expect("room");
        let empty = Settings::open_empty("app").expect("it is open");
        assert_eq!(empty.i64("n"), None);
        settings.clear();
    });
    held.let_go();
    held.let_go();
    join_savers(&settings);
}

#[test]
fn a_save_outlives_the_app() {
    let folder = TemporaryFolder::new();
    let (mut app, opened) = app_with(&folder, || Settings::open("app"));
    let settings = opened.expect("no file");
    let held = hold_writes(&settings);
    app.update(|| settings.set_bool("on", true)).expect("room");
    held.reach();
    drop(app);
    held.let_go();
    join_savers(&settings);
    let settings_folder = folder.join("no_backup").join("framebind-settings");
    assert_eq!(on_disk(&settings_folder).bool("on"), Some(true));
}

/// The check is a `debug_assert!`, so a release build has none.
#[cfg(debug_assertions)]
#[test]
fn flush_from_the_ui_thread_panics() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let folder = TemporaryFolder::new();
    let (_app, opened) = app_with(&folder, || Settings::open("app"));
    let settings = opened.expect("no file");
    let flushed = catch_unwind(AssertUnwindSafe(|| settings.flush()));
    let panic = flushed.expect_err("a flush on the UI thread");
    let message = panic.downcast_ref::<String>().expect("a message");
    assert_eq!(message, FLUSH_ON_THE_UI_THREAD);
    assert_eq!(flush(&settings), Ok(()));
    // The thread is the handle's own: a worker's handle to the same file has none.
    let settings_folder = folder.join("no_backup").join("framebind-settings");
    let worker = Settings::open_in(&settings_folder, "app").expect("it is open");
    assert!(Arc::ptr_eq(&worker.shared, &settings.shared));
    assert_eq!(worker.flush(), Ok(()), "nothing to save, and no check");
    let clone = catch_unwind(AssertUnwindSafe(|| settings.clone().flush()));
    assert!(clone.is_err(), "a clone keeps its handle's thread");
}

#[cfg(unix)]
#[test]
fn a_linked_app_folder_is_refused() {
    let folder = TemporaryFolder::new();
    let no_backup = folder.join("no_backup");
    fs::create_dir(&no_backup).expect("a folder");
    fs::create_dir(folder.join("elsewhere")).expect("a folder");
    let link = no_backup.join("framebind-settings");
    std::os::unix::fs::symlink(folder.join("elsewhere"), link).expect("a link");
    let (_app, opened) = app_with(&folder, || Settings::open("app"));
    assert_eq!(opened.err(), Some(SettingsError::FolderRefused));
    let (_app, opened) = app_with(&folder, || Settings::open_empty("app"));
    assert_eq!(opened.err(), Some(SettingsError::FolderRefused));
}
