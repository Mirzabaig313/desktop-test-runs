//! The values `nativeCreate` hands to the app (the info array, the version code, the OS level,
//! the locale and the accent), and the locale, the lifecycle and the accent on later changes:
//! each decoded strictly, a refused part left out with one fixed log line that names its slot
//! or part, never its value.

use super::*;
use crate::host::values::{
    AccentArgb, CreateValues, INFO_APP_VERSION, INFO_CACHE, INFO_FILES, INFO_LENGTH, INFO_MAKER,
    INFO_MODEL, INFO_NO_BACKUP, INFO_OS_VERSION, Slot, host_values,
};
use framebind_core::{
    AppFolders, AppVersion, DeviceInfo, Env, HostValues, Lifecycle, Locale, MAX_DEVICE_TEXT_BYTES,
    Rgba, SystemAccent, app_folders, app_version, device_info,
};

/// An absolute folder under the temporary folder (absolute on every target).
fn folder(name: &str) -> String {
    std::env::temp_dir()
        .join(name)
        .to_string_lossy()
        .into_owned()
}

/// A full info array, as `HostActivity` fills it.
fn info() -> Vec<Slot> {
    let mut slots: Vec<Slot> = (0..INFO_LENGTH).map(|_| Slot::Absent).collect();
    slots[INFO_FILES] = Slot::Text(folder("files"));
    slots[INFO_CACHE] = Slot::Text(folder("cache"));
    slots[INFO_NO_BACKUP] = Slot::Text(folder("no_backup"));
    slots[INFO_APP_VERSION] = Slot::Text("1.2.3".to_owned());
    slots[INFO_OS_VERSION] = Slot::Text("16".to_owned());
    slots[INFO_MAKER] = Slot::Text("Maker".to_owned());
    slots[INFO_MODEL] = Slot::Text("Model 7".to_owned());
    slots
}

const LIGHT: i32 = 0xFF11_2233_u32 as i32;
const DARK: i32 = 0xFF44_5566_u32 as i32;

fn accent() -> AccentArgb {
    AccentArgb {
        light: LIGHT,
        dark: DARK,
        has: true,
    }
}

fn the_accent() -> SystemAccent {
    SystemAccent::new(Rgba(0x11, 0x22, 0x33, 255), Rgba(0x44, 0x55, 0x66, 255))
}

/// The values of `info` with the other inputs at their usual values, and the log lines.
fn decode(
    info: Option<&[Slot]>,
    tag: Option<&str>,
    accent: AccentArgb,
) -> (HostValues, Vec<String>) {
    let (log_lines, log) = recording_log();
    let values = host_values(
        &CreateValues {
            info,
            version_code: 42,
            os_level: 35,
            locale_tag: tag,
            accent,
        },
        &log,
    );
    (values, lines(&log_lines))
}

fn device(model: &str) -> DeviceInfo {
    DeviceInfo::new("Android", "16", 35, "Maker", model).expect("a valid device")
}

fn folders() -> AppFolders {
    AppFolders::new(folder("files"), folder("cache"), folder("no_backup")).expect("valid folders")
}

/// What the root's build read, and the app's `Env`.
type Seen = Rc<
    RefCell<
        Option<(
            Option<AppFolders>,
            Option<DeviceInfo>,
            Option<AppVersion>,
            Env,
        )>,
    >,
>;

/// A host whose app was built with `values`, and what its root read.
fn started(values: HostValues) -> (Host, Seen) {
    let seen: Seen = Rc::default();
    let s = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            *s.borrow_mut() = Some((app_folders(), device_info(), app_version(), cx.env()));
            framebind_widgets::spacer().build(cx)
        }
    })
    .with_host_values(values);
    let (host, _) = host_with(config);
    (host, seen)
}

fn env_of(seen: &Seen) -> Env {
    seen.borrow().as_ref().expect("the root was built").3
}

#[test]
fn create_values_reach_the_app() {
    let slots = info();
    let (values, log) = decode(Some(&slots), Some("en-GB"), accent());
    assert!(log.is_empty(), "nothing refused: {log:?}");
    let (mut host, seen) = started(values);
    {
        let read = seen.borrow();
        let (folders_read, device_read, version_read, _) = read.as_ref().expect("built");
        assert_eq!(folders_read.as_ref(), Some(&folders()));
        assert_eq!(device_read.as_ref(), Some(&device("Model 7")));
        let version = version_read.as_ref().expect("a version");
        assert_eq!((version.name(), version.build()), ("1.2.3", 42));
    }
    let env = env_of(&seen);
    let locale = host.core.app.update(|| env.locale.get_untracked());
    assert_eq!(locale.tag(), "en-GB");
    let accent = host.core.app.update(|| env.system_accent.get_untracked());
    assert_eq!(accent, Some(the_accent()));
}

#[test]
fn a_short_info_array_gives_no_values() {
    let slots = info();
    for len in [0, INFO_LENGTH - 1, INFO_LENGTH + 1] {
        let mut wrong: Vec<Slot> = slots.iter().take(len).cloned().collect();
        while wrong.len() < len {
            wrong.push(Slot::Text("1".to_owned()));
        }
        let (values, log) = decode(Some(&wrong), Some("en-GB"), accent());
        let expected = HostValues::new()
            .with_locale(Locale::parse("en-GB").expect("a tag"))
            .with_system_accent(the_accent());
        assert_eq!(
            values, expected,
            "length {len}: no folders, device or version"
        );
        assert_eq!(log, ["host_values=Refused part=info"], "length {len}");
    }
    let (values, log) = decode(None, None, AccentArgb::NONE);
    assert_eq!(values, HostValues::new(), "a null array");
    assert_eq!(log, ["host_values=Refused part=info"]);
    // The app still starts and draws.
    let (mut host, seen) = started(values);
    assert!(seen.borrow().as_ref().is_some_and(|s| s.0.is_none()));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    draw(&mut host, &probe, 0);
}

#[test]
fn a_relative_path_slot_gives_no_folders() {
    let mut slots = info();
    slots[INFO_CACHE] = Slot::Text("relative/cache".to_owned());
    let (values, log) = decode(Some(&slots), None, AccentArgb::NONE);
    let expected = HostValues::new()
        .with_device(device("Model 7"))
        .with_app_version(AppVersion::new("1.2.3", 42).expect("a version"));
    assert_eq!(values, expected, "the folders left out, the rest kept");
    assert_eq!(log, ["host_values=Refused slot=1"]);
}

#[test]
fn a_null_slot_leaves_that_value_out() {
    let mut slots = info();
    slots[INFO_MODEL] = Slot::Absent;
    slots[INFO_APP_VERSION] = Slot::Absent;
    let (values, log) = decode(Some(&slots), None, AccentArgb::NONE);
    let expected = HostValues::new()
        .with_folders(folders())
        .with_device(device(""))
        .with_app_version(AppVersion::new("", 42).expect("a version"));
    assert_eq!(values, expected, "an absent text is empty");
    assert!(log.is_empty(), "absent is not refused: {log:?}");
    // A folder needs all three paths.
    let mut slots = info();
    slots[INFO_NO_BACKUP] = Slot::Absent;
    let (values, log) = decode(Some(&slots), None, AccentArgb::NONE);
    let expected = HostValues::new()
        .with_device(device("Model 7"))
        .with_app_version(AppVersion::new("1.2.3", 42).expect("a version"));
    assert_eq!(values, expected);
    assert!(log.is_empty(), "{log:?}");
}

#[test]
fn a_device_text_past_its_cap_is_refused() {
    let mut slots = info();
    slots[INFO_MAKER] = Slot::Text("m".repeat(MAX_DEVICE_TEXT_BYTES + 1));
    let (values, log) = decode(Some(&slots), None, AccentArgb::NONE);
    let expected = HostValues::new()
        .with_folders(folders())
        .with_app_version(AppVersion::new("1.2.3", 42).expect("a version"));
    assert_eq!(values, expected, "the device left out");
    assert_eq!(log, ["host_values=Refused slot=5"]);
    // At the cap it is kept.
    slots[INFO_MAKER] = Slot::Text("m".repeat(MAX_DEVICE_TEXT_BYTES));
    assert!(decode(Some(&slots), None, AccentArgb::NONE).1.is_empty());
}

#[test]
fn an_unreadable_slot_is_refused() {
    let mut slots = info();
    slots[INFO_OS_VERSION] = Slot::Unreadable;
    let (values, log) = decode(Some(&slots), None, AccentArgb::NONE);
    let expected = HostValues::new()
        .with_folders(folders())
        .with_app_version(AppVersion::new("1.2.3", 42).expect("a version"));
    assert_eq!(values, expected);
    assert_eq!(log, ["host_values=Refused slot=4"]);
}

#[test]
fn negative_numbers_are_refused() {
    let slots = info();
    let (log_lines, log) = recording_log();
    let values = host_values(
        &CreateValues {
            info: Some(&slots),
            version_code: -1,
            os_level: -1,
            locale_tag: None,
            accent: AccentArgb::NONE,
        },
        &log,
    );
    assert_eq!(values, HostValues::new().with_folders(folders()));
    assert_eq!(
        lines(&log_lines),
        [
            "host_values=Refused part=os_level",
            "host_values=Refused part=version_code"
        ]
    );
}

#[test]
fn a_bad_locale_tag_is_left_out() {
    for bad in ["en_GB", "", "en--GB", "caf\u{e9}"] {
        let (values, log) = decode(None, Some(bad), AccentArgb::NONE);
        assert_eq!(values, HostValues::new(), "{bad:?}");
        assert_eq!(
            log,
            [
                "host_values=Refused part=info",
                "host_values=Refused part=locale"
            ],
            "{bad:?}"
        );
    }
    // A tag that could not be read is unknown, not refused.
    let (values, log) = decode(None, None, AccentArgb::NONE);
    assert_eq!(values, HostValues::new());
    assert_eq!(log, ["host_values=Refused part=info"]);
}

#[test]
fn a_locale_change_reaches_env() {
    let slots = info();
    let (values, _) = decode(Some(&slots), Some("en-GB"), AccentArgb::NONE);
    let (mut host, seen) = started(values);
    let env = env_of(&seen);
    let (log_lines, log) = recording_log();
    assert!(
        host.locale(Some("de-DE"), &log),
        "a new locale wants a frame"
    );
    assert_eq!(
        host.core.app.update(|| env.locale.get_untracked()).tag(),
        "de-DE"
    );
    assert!(
        !host.locale(Some("de-DE"), &log),
        "the same locale wants none"
    );
    assert!(
        !host.locale(Some("de_DE"), &log),
        "a bad tag changes nothing"
    );
    assert!(!host.locale(None, &log), "an unread tag changes nothing");
    assert_eq!(
        host.core.app.update(|| env.locale.get_untracked()).tag(),
        "de-DE"
    );
    assert_eq!(lines(&log_lines), ["host_values=Refused part=locale"]);
}

#[test]
fn resume_and_pause_make_the_lifecycle() {
    let (mut host, seen) = started(HostValues::new());
    let env = env_of(&seen);
    let lifecycle = |host: &mut Host| host.core.app.update(|| env.lifecycle.get_untracked());
    assert_eq!(lifecycle(&mut host), Lifecycle::Active, "active at start");
    assert!(!host.active(true), "already active");
    assert!(host.active(false), "onPause wants a frame");
    assert_eq!(lifecycle(&mut host), Lifecycle::Inactive);
    assert!(!host.active(false), "the same again wants none");
    host.foreground(false);
    assert_eq!(lifecycle(&mut host), Lifecycle::Background, "onStop");
    host.foreground(true);
    assert_eq!(
        lifecycle(&mut host),
        Lifecycle::Inactive,
        "onStart, not yet resumed"
    );
    assert!(host.active(true), "onResume");
    assert_eq!(lifecycle(&mut host), Lifecycle::Active);
}

#[test]
fn an_accent_with_alpha_is_refused() {
    let translucent = AccentArgb {
        light: 0xFE11_2233_u32 as i32,
        dark: DARK,
        has: true,
    };
    let (values, log) = decode(None, None, translucent);
    assert_eq!(values, HostValues::new(), "no start accent");
    assert_eq!(
        log,
        [
            "host_values=Refused part=info",
            "host_values=Refused part=accent"
        ]
    );

    let (mut host, seen) = started(values);
    let env = env_of(&seen);
    let read = |host: &mut Host| host.core.app.update(|| env.system_accent.get_untracked());
    let (log_lines, log) = recording_log();
    assert!(
        host.system_accent(accent(), &log),
        "an accent wants a frame"
    );
    assert_eq!(read(&mut host), Some(the_accent()));
    assert!(
        !host.system_accent(accent(), &log),
        "the same accent wants none"
    );
    let dark_translucent = AccentArgb {
        dark: 0x8044_5566_u32 as i32,
        ..accent()
    };
    assert!(
        host.system_accent(dark_translucent, &log),
        "refused: the accent goes"
    );
    assert_eq!(read(&mut host), None);
    assert!(host.system_accent(accent(), &log));
    assert!(
        host.system_accent(AccentArgb::NONE, &log),
        "the platform has none"
    );
    assert_eq!(read(&mut host), None);
    assert_eq!(lines(&log_lines), ["host_values=Refused part=accent"]);
}

#[test]
fn refusals_log_the_slot_not_the_value() {
    let marker = "QXMARKER";
    let mut slots = info();
    slots[INFO_FILES] = Slot::Text(format!("{marker}/files"));
    slots[INFO_MAKER] = Slot::Text(format!("{marker}\u{7}"));
    slots[INFO_APP_VERSION] = Slot::Text(format!("{marker}\n"));
    let translucent = AccentArgb {
        light: 0x0011_2233,
        ..accent()
    };
    let (values, log) = decode(Some(&slots), Some(&format!("{marker}_x")), translucent);
    assert_eq!(values, HostValues::new(), "every part refused");
    assert_eq!(
        log,
        [
            "host_values=Refused slot=0",
            "host_values=Refused slot=5",
            "host_values=Refused slot=3",
            "host_values=Refused part=locale",
            "host_values=Refused part=accent",
        ]
    );
    assert!(log.iter().all(|line| !line.contains(marker)));
}

/// The Kotlin side of the info array and the exports, read as text: the JNI entries are built
/// for Android only, so a host test checks each pair by name, as the keyboard's test does.
const HOST_VALUES_KOTLIN: &str =
    include_str!("../../../../../android/host/src/main/java/dev/framebind/host/HostValues.kt");
const EXPORTS: &str = include_str!("../../jni_exports/host_values.rs");
const CREATE_EXPORT: &str = include_str!("../../lib.rs");
const BRIDGE: &str =
    include_str!("../../../../../android/host/src/main/java/dev/framebind/host/RustBridge.kt");

/// The value of `const val <name> = <n>` in `HostValues.kt`.
fn kotlin_slot(name: &str) -> usize {
    let head = format!("const val {name} = ");
    let found: Vec<usize> = HOST_VALUES_KOTLIN
        .lines()
        .filter_map(|line| line.trim().strip_prefix(&head))
        .map(|value| value.trim().parse().expect("a number"))
        .collect();
    assert_eq!(found.len(), 1, "HostValues.kt has one {name}");
    found[0]
}

#[test]
fn info_slots_equal_their_kotlin_twins() {
    for (name, slot) in [
        ("INFO_FILES", INFO_FILES),
        ("INFO_CACHE", INFO_CACHE),
        ("INFO_NO_BACKUP", INFO_NO_BACKUP),
        ("INFO_APP_VERSION", INFO_APP_VERSION),
        ("INFO_OS_VERSION", INFO_OS_VERSION),
        ("INFO_MAKER", INFO_MAKER),
        ("INFO_MODEL", INFO_MODEL),
        ("INFO_LENGTH", INFO_LENGTH),
    ] {
        assert_eq!(kotlin_slot(name), slot, "{name}");
    }
}

#[test]
fn the_bridge_declares_the_host_value_exports() {
    let create = [
        "@JvmStatic external fun nativeCreate(",
        "        fontPath: String,",
        "        info: Array<String?>,",
        "        versionCode: Long,",
        "        osLevel: Int,",
        "        accentLight: Int,",
        "        accentDark: Int,",
        "        hasAccent: Boolean,",
        "    ): Long",
    ]
    .join("\n");
    assert_eq!(BRIDGE.matches(create.as_str()).count(), 1, "{create}");
    let rust_args = [
        "font_path: JString<'caller>,",
        "info: JObjectArray<'caller, JString<'caller>>,",
        "version_code: jlong,",
        "os_level: jint,",
        "accent_light: jint,",
        "accent_dark: jint,",
        "has_accent: jboolean,",
    ];
    let export = CREATE_EXPORT
        .split("fn Java_dev_framebind_host_RustBridge_nativeCreate<")
        .nth(1)
        .and_then(|rest| rest.split(") -> jlong").next())
        .expect("lib.rs exports nativeCreate");
    let args: Vec<&str> = export
        .lines()
        .map(str::trim)
        .filter(|line| rust_args.contains(line))
        .collect();
    assert_eq!(
        args, rust_args,
        "the Rust export takes Kotlin's arguments in order"
    );
    for (export, declared) in [
        (
            "nativeLocale<",
            "@JvmStatic external fun nativeLocale(host: Long): Boolean",
        ),
        (
            "nativeActive<",
            "@JvmStatic external fun nativeActive(host: Long, active: Boolean): Boolean",
        ),
        (
            "nativeSystemAccent<",
            "@JvmStatic external fun nativeSystemAccent(\n        host: Long,\n        \
             light: Int,\n        dark: Int,\n        has: Boolean,\n    ): Boolean",
        ),
    ] {
        let name = format!("pub extern \"system\" fn Java_dev_framebind_host_RustBridge_{export}");
        assert_eq!(EXPORTS.matches(&name).count(), 1, "{export}");
        assert_eq!(BRIDGE.matches(declared).count(), 1, "{declared}");
    }
}

#[test]
fn the_first_equal_call_reports_no_change() {
    let (log_lines, log) = recording_log();
    let (values, _) = decode(None, Some("en-GB"), accent());
    let (mut host, _) = started(values);
    assert!(!host.locale(Some("en-GB"), &log), "the start locale again");
    assert!(
        !host.system_accent(accent(), &log),
        "the start accent again"
    );
    let (mut host, _) = started(HostValues::new());
    assert!(!host.locale(Some("und"), &log), "no start locale is und");
    assert!(
        !host.system_accent(AccentArgb::NONE, &log),
        "no start accent is none"
    );
    assert!(
        host.system_accent(accent(), &log),
        "a new accent is a change"
    );
    assert!(lines(&log_lines).is_empty());
}
