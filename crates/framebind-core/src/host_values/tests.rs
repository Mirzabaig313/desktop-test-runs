//! The host values: their checks, their `Debug`, and their reads inside the app.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::{
    AppFolders, AppVersion, DeviceInfo, HostValueError, HostValues, MAX_DEVICE_TEXT_BYTES,
    MAX_FOLDER_PATH_BYTES, app_folders, app_version, device_info,
};
use crate::test_support::painter;
use crate::{App, BuildCx, Runtime};

/// An absolute path to `name` in the system's temporary folder: absolute on every target.
fn folder(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

fn folders() -> AppFolders {
    AppFolders::new(folder("files"), folder("cache"), folder("no_backup"))
        .expect("absolute, short, no NUL")
}

fn device() -> DeviceInfo {
    DeviceInfo::new("TestOS", "16", 36, "Maker", "Model 7").expect("short, printable")
}

fn version() -> AppVersion {
    AppVersion::new("1.2.3", 42).expect("short, printable")
}

/// What the root's build read from the three readers.
type Seen = (Option<AppFolders>, Option<DeviceInfo>, Option<AppVersion>);

/// Builds an app on `values` whose root's build reads the three readers, and returns what it
/// read.
fn read_in_build(values: HostValues) -> Seen {
    let seen: Rc<RefCell<Option<Seen>>> = Rc::default();
    let out = Rc::clone(&seen);
    let app = App::with_host_values(painter(), values, move || {
        move |cx: &mut BuildCx| {
            *out.borrow_mut() = Some((app_folders(), device_info(), app_version()));
            cx.element()
        }
    });
    drop(app);
    seen.take().expect("the root was built")
}

#[test]
fn the_root_build_reads_the_folders() {
    let values = HostValues::new()
        .with_folders(folders())
        .with_device(device())
        .with_app_version(version());
    let (read_folders, read_device, read_version) = read_in_build(values);
    let read_folders = read_folders.expect("the host gave folders");
    assert_eq!(read_folders.files(), folder("files"));
    assert_eq!(read_folders.cache(), folder("cache"));
    assert_eq!(read_folders.no_backup(), folder("no_backup"));
    assert_eq!(read_device, Some(device()));
    assert_eq!(read_version, Some(version()));
}

#[test]
fn no_host_values_read_as_none() {
    assert_eq!(read_in_build(HostValues::new()), (None, None, None));
    assert_eq!(read_in_build(HostValues::default()), (None, None, None));
}

#[test]
fn app_new_gives_no_host_values() {
    let seen: Rc<RefCell<Option<Seen>>> = Rc::default();
    let out = Rc::clone(&seen);
    drop(App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            *out.borrow_mut() = Some((app_folders(), device_info(), app_version()));
            cx.element()
        }
    }));
    assert_eq!(seen.take(), Some((None, None, None)));
}

#[test]
fn each_app_reads_its_own_values() {
    // An app built inside another's build reads its own values, and the outer app reads its
    // own again after.
    let reads: Rc<RefCell<Vec<Option<AppVersion>>>> = Rc::default();
    let outer = Rc::clone(&reads);
    let app = App::with_host_values(
        painter(),
        HostValues::new().with_app_version(version()),
        move || {
            move |cx: &mut BuildCx| {
                outer.borrow_mut().push(app_version());
                let inner = Rc::clone(&outer);
                drop(App::new(painter(), move || {
                    move |cx: &mut BuildCx| {
                        inner.borrow_mut().push(app_version());
                        cx.element()
                    }
                }));
                outer.borrow_mut().push(app_version());
                cx.element()
            }
        },
    );
    drop(app);
    assert_eq!(*reads.borrow(), [Some(version()), None, Some(version())]);
}

#[test]
#[should_panic(expected = "Runtime::enter")]
fn a_read_outside_the_runtime_panics() {
    drop(app_folders());
}

#[test]
fn a_read_in_a_bare_runtime_is_none() {
    let rt = Runtime::new();
    assert_eq!(
        rt.enter(|| (app_folders(), device_info(), app_version())),
        (None, None, None)
    );
}

#[test]
fn a_relative_folder_is_refused() {
    let relative = PathBuf::from("files");
    for (files, cache, no_backup) in [
        (relative.clone(), folder("cache"), folder("no_backup")),
        (folder("files"), relative.clone(), folder("no_backup")),
        (folder("files"), folder("cache"), relative.clone()),
    ] {
        assert_eq!(
            AppFolders::new(files, cache, no_backup).map(|_| ()),
            Err(HostValueError::RelativePath)
        );
    }
}

#[test]
fn an_empty_folder_is_refused() {
    assert_eq!(
        AppFolders::new("", folder("cache"), folder("no_backup")).map(|_| ()),
        Err(HostValueError::RelativePath)
    );
}

/// An absolute path of exactly `len` bytes.
fn path_of_len(len: usize) -> PathBuf {
    let base = folder("x");
    let base_len = base.as_os_str().len();
    let mut name = String::from("x");
    name.push_str(&"a".repeat(len - base_len));
    folder(&name)
}

#[test]
fn a_folder_at_the_limit_is_kept() {
    let at = path_of_len(MAX_FOLDER_PATH_BYTES);
    assert_eq!(at.as_os_str().len(), MAX_FOLDER_PATH_BYTES);
    let kept = AppFolders::new(at.clone(), at.clone(), at.clone()).expect("at the limit");
    assert_eq!(kept.files(), at);
}

#[test]
fn a_folder_past_the_limit_is_refused() {
    let past = path_of_len(MAX_FOLDER_PATH_BYTES + 1);
    assert_eq!(past.as_os_str().len(), MAX_FOLDER_PATH_BYTES + 1);
    for (files, cache, no_backup) in [
        (past.clone(), folder("cache"), folder("no_backup")),
        (folder("files"), past.clone(), folder("no_backup")),
        (folder("files"), folder("cache"), past.clone()),
    ] {
        assert_eq!(
            AppFolders::new(files, cache, no_backup).map(|_| ()),
            Err(HostValueError::PathTooLong)
        );
    }
}

#[test]
fn a_folder_with_nul_is_refused() {
    let with_nul = folder("fi\0les");
    for (files, cache, no_backup) in [
        (with_nul.clone(), folder("cache"), folder("no_backup")),
        (folder("files"), with_nul.clone(), folder("no_backup")),
        (folder("files"), folder("cache"), with_nul.clone()),
    ] {
        assert_eq!(
            AppFolders::new(files, cache, no_backup).map(|_| ()),
            Err(HostValueError::PathHasNul)
        );
    }
}

/// The five device texts with `bad` in slot `slot` and good texts elsewhere.
fn device_with(slot: usize, bad: &str) -> Result<DeviceInfo, HostValueError> {
    let mut texts = ["TestOS", "16", "Maker", "Model 7"].map(String::from);
    texts[slot] = bad.to_owned();
    let [os_name, os_version, maker, model] = texts;
    DeviceInfo::new(os_name, os_version, 36, maker, model)
}

#[test]
fn device_text_at_its_limit_is_kept() {
    let at = "a".repeat(MAX_DEVICE_TEXT_BYTES);
    for slot in 0..4 {
        assert!(device_with(slot, &at).is_ok(), "slot {slot}");
    }
    assert!(AppVersion::new(at, 1).is_ok());
}

#[test]
fn device_text_past_its_limit_is_refused() {
    let past = "a".repeat(MAX_DEVICE_TEXT_BYTES + 1);
    for slot in 0..4 {
        assert_eq!(
            device_with(slot, &past).map(|_| ()),
            Err(HostValueError::TextTooLong),
            "slot {slot}"
        );
    }
    // Counted in bytes: 43 three-byte characters are 129 bytes.
    let wide = "\u{20ac}".repeat(43);
    assert_eq!(
        device_with(3, &wide).map(|_| ()),
        Err(HostValueError::TextTooLong)
    );
}

#[test]
fn a_device_text_with_a_control_is_refused() {
    for bad in ["Model\n7", "Mod\0el", "Model\u{7f}", "Model\u{85}"] {
        for slot in 0..4 {
            assert_eq!(
                device_with(slot, bad).map(|_| ()),
                Err(HostValueError::TextNotPrintable),
                "slot {slot}"
            );
        }
    }
}

#[test]
fn an_app_version_name_is_checked() {
    let past = "a".repeat(MAX_DEVICE_TEXT_BYTES + 1);
    assert_eq!(
        AppVersion::new(past, 1).map(|_| ()),
        Err(HostValueError::TextTooLong)
    );
    assert_eq!(
        AppVersion::new("1.0\n", 1).map(|_| ()),
        Err(HostValueError::TextNotPrintable)
    );
}

#[test]
fn an_empty_device_text_is_kept() {
    let empty = DeviceInfo::new("", "", 0, "", "").expect("empty is printable");
    assert_eq!((empty.os_name(), empty.model()), ("", ""));
    assert_eq!(AppVersion::new("", 0).expect("empty").name(), "");
}

#[test]
fn the_readers_give_what_was_made() {
    let device = device();
    assert_eq!(
        (
            device.os_name(),
            device.os_version(),
            device.os_level(),
            device.maker(),
            device.model()
        ),
        ("TestOS", "16", 36, "Maker", "Model 7")
    );
    let version = version();
    assert_eq!((version.name(), version.build()), ("1.2.3", 42));
}

#[test]
fn folders_debug_prints_lengths_only() {
    let folders = folders();
    let shown = format!("{folders:?}");
    let len = |p: PathBuf| p.as_os_str().len();
    assert_eq!(
        shown,
        format!(
            "AppFolders {{ files_len: {}, cache_len: {}, no_backup_len: {} }}",
            len(folder("files")),
            len(folder("cache")),
            len(folder("no_backup"))
        )
    );
    assert!(!shown.contains("no_backup/") && !shown.contains("files/"));
}

#[test]
fn device_and_version_debug_print_lengths_only() {
    assert_eq!(
        format!("{:?}", device()),
        "DeviceInfo { os_name_len: 6, os_version_len: 2, os_level: 36, maker_len: 5, \
         model_len: 7 }"
    );
    assert_eq!(
        format!("{:?}", version()),
        "AppVersion { name_len: 5, build: 42 }"
    );
    let values = HostValues::new()
        .with_device(device())
        .with_app_version(version());
    let shown = format!("{values:?}");
    assert!(
        !shown.contains("Maker") && !shown.contains("1.2.3"),
        "{shown}"
    );
}

#[test]
fn errors_display_a_fixed_sentence() {
    let shown = [
        HostValueError::RelativePath,
        HostValueError::PathTooLong,
        HostValueError::PathHasNul,
        HostValueError::TextTooLong,
        HostValueError::TextNotPrintable,
    ]
    .map(|error| error.to_string());
    assert_eq!(
        shown,
        [
            "a folder path is not absolute.",
            "a folder path is too long.",
            "a folder path holds a NUL byte.",
            "a host text is too long.",
            "a host text holds a control character.",
        ]
    );
}

#[test]
fn folders_are_send() {
    fn assert_send<T: Send + Sync>() {}
    assert_send::<AppFolders>();
    assert_send::<DeviceInfo>();
    assert_send::<AppVersion>();
    assert_send::<HostValues>();
}

#[test]
fn a_later_with_replaces_the_earlier() {
    let other = AppVersion::new("2.0", 7).expect("short");
    let values = HostValues::new()
        .with_app_version(version())
        .with_app_version(other.clone());
    assert_eq!(read_in_build(values).2, Some(other));
}
