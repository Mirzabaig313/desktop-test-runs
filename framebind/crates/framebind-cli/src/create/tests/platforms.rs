//! `create --platforms`: which files each subset writes, the refusals, and the same files on
//! every host system.

use super::{app_root, failure, machine, make_app, options};
use crate::arguments::CreateOptions;
use crate::exit::Outcome;
use crate::project::apple::read_apple;
use crate::project::find;
use crate::system::fake::FakeSystem;
use crate::system::{Os, System};

fn with_platforms(list: &str) -> CreateOptions {
    CreateOptions {
        platforms: Some(list.to_owned()),
        ..options("hello", true)
    }
}

/// Whether the app `os` holds at `relative` (`/` between the names) a file.
fn has(fake: &FakeSystem, os: Os, relative: &str) -> bool {
    fake.is_file(
        &relative
            .split('/')
            .fold(app_root(os), |path, part| path.join(part)),
    )
}

#[test]
fn each_subset_writes_the_files_of_its_platforms() {
    for list in [
        "android",
        "ios",
        "mac",
        "linux",
        "windows",
        "android,ios",
        "mac,android",
        "ios,mac",
        "linux,ios",
        "android,ios,mac",
        "android,ios,mac,linux,windows",
    ] {
        let fake = machine(Os::MacOs, 0);
        make_app(&with_platforms(list), false, &fake).expect("created");
        let names = |word: &str| list.split(',').any(|given| given == word);
        let (android, ios, mac) = (names("android"), names("ios"), names("mac"));
        let (linux, windows) = (names("linux"), names("windows"));
        for (file, written) in [
            ("Cargo.toml", true),
            ("crates/hello/src/lib.rs", true),
            ("framebind-app.properties", android),
            ("android/gradlew", android),
            ("crates/hello-android/src/lib.rs", android),
            ("framebind-apple.properties", ios || mac),
            ("crates/hello-apple/src/lib.rs", ios || mac),
            ("apple/App/PrivacyInfo.xcprivacy", ios || mac),
            ("apple/FramebindHost/VERSION", ios || mac),
            ("apple/App/iOS/Info.plist", ios),
            ("apple/App/macOS/Info.plist", mac),
            ("framebind-desktop.properties", linux || windows),
            ("crates/hello-desktop/src/main.rs", linux || windows),
            ("crates/hello-desktop/icon.svg", linux),
            ("crates/hello-desktop/build.rs", windows),
            (".cargo/config.toml", windows),
        ] {
            assert_eq!(has(&fake, Os::MacOs, file), written, "{list}: {file}");
        }
    }
}

#[test]
fn no_platforms_option_means_all_five() {
    let fake = machine(Os::MacOs, 0);
    make_app(&options("hello", true), false, &fake).expect("created");
    for file in [
        "android/gradlew",
        "apple/App/iOS/Info.plist",
        "apple/App/macOS/Info.plist",
        "crates/hello-desktop/icon.svg",
        "crates/hello-desktop/icon.ico",
    ] {
        assert!(has(&fake, Os::MacOs, file), "{file}");
    }
}

#[test]
fn a_bad_platforms_list_writes_nothing() {
    for list in [
        "",
        "web",
        "android,android",
        "android, ios",
        "Android",
        "ios,",
    ] {
        let fake = machine(Os::MacOs, 0);
        let stopped = failure(make_app(&with_platforms(list), false, &fake));
        assert_eq!(stopped.outcome(), Outcome::BadArguments, "{list:?}");
        assert_eq!(
            stopped.message(),
            Some(
                "--platforms takes android, ios, mac, linux and windows joined by commas, each at \
                 most once"
            ),
            "{list:?}"
        );
        assert_eq!(fake.file_paths().len(), 1, "{list:?}: cargo only");
    }
}

#[test]
fn every_subset_checks_the_id_alike() {
    let refused = [
        "com.example.class",
        "dev.framebind.hello",
        "DEV.Framebind.hello",
        "com.con.hello",
        "com.example.NUL",
        "single",
        "com.1bad.hello",
    ];
    for list in ["android", "ios", "mac", "ios,mac", "linux", "windows"] {
        for id in refused {
            let fake = machine(Os::MacOs, 0);
            let given = CreateOptions {
                id: Some(id.to_owned()),
                ..with_platforms(list)
            };
            let stopped = failure(make_app(&given, false, &fake));
            assert_eq!(stopped.outcome(), Outcome::BadArguments, "{list} {id}");
            assert_eq!(fake.file_paths().len(), 1, "{list} {id}: nothing written");
        }
    }
}

#[test]
fn apple_files_are_written_on_every_host() {
    for os in Os::ALL {
        let fake = machine(os, 0);
        make_app(&options("hello", true), false, &fake).expect("created");
        for file in [
            "crates/hello-apple/Cargo.toml",
            "apple/App/iOS/Info.plist",
            "apple/App/iOS/SceneDelegate.swift",
            "apple/App/macOS/Info.plist",
            "apple/App/PrivacyInfo.xcprivacy",
            "apple/App/Assets.xcassets/AppIcon.appiconset/AppIcon.png",
            "apple/FramebindHost/Sources/FramebindHost/iOS/HostView.swift",
            "apple/FramebindHost/Sources/FramebindHost/macOS/HostApp.swift",
            "apple/FramebindHost/VERSION",
        ] {
            assert!(has(&fake, os, file), "{os:?}: {file}");
        }
    }
}

/// Every file of the app on `os` as its path below the app (names joined by `/`) and bytes.
pub(super) fn written_files(fake: &FakeSystem, os: Os) -> Vec<(String, Vec<u8>)> {
    let root = app_root(os);
    let mut files: Vec<(String, Vec<u8>)> = fake
        .file_paths()
        .into_iter()
        .filter_map(|path| {
            let below = path.strip_prefix(&root).ok()?.to_path_buf();
            let name: Vec<String> = below
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            let bytes = fake.read(&path).expect("a written file is read");
            Some((name.join("/"), bytes))
        })
        .collect();
    files.sort();
    files
}

#[test]
fn every_host_writes_the_same_paths_and_bytes() {
    let reference = machine(Os::MacOs, 0);
    make_app(&options("hello", true), false, &reference).expect("created");
    let wanted = written_files(&reference, Os::MacOs);
    assert!(wanted.len() > 70, "{} files", wanted.len());
    for os in [Os::Linux, Os::Windows] {
        let fake = machine(os, 0);
        make_app(&options("hello", true), false, &fake).expect("created");
        let found = written_files(&fake, os);
        let names = |files: &[(String, Vec<u8>)]| -> Vec<String> {
            files.iter().map(|(name, _)| name.clone()).collect()
        };
        assert_eq!(names(&found), names(&wanted), "{os:?}: paths");
        for ((name, bytes), (_, expected)) in found.iter().zip(&wanted) {
            assert!(bytes == expected, "{os:?}: {name} differs");
        }
    }
}

/// What `create` prints after "run:" on `os` for an app with `list`.
fn printed_steps(os: Os, list: &str) -> String {
    let printed = make_app(&with_platforms(list), false, &machine(os, 0)).expect("created");
    let (_, steps) = printed
        .split_once("Next, go to the new app's folder and run:\n")
        .unwrap_or_else(|| panic!("no steps in {printed}"));
    steps.to_owned()
}

const DOCTOR: &str = "  framebind doctor\n";
const LINUX: &str = "  framebind run linux  (the app, on this machine)\n";
const WINDOWS: &str = "  framebind run windows  (the app, on this machine)\n";
const MAC: &str = "  framebind run mac  (the app, on this Mac)\n";
const SIMULATOR: &str = "  framebind run ios-sim  (the app, in an iOS Simulator that is booted)\n";
const PHONE: &str = "  framebind run  (the app, on an Android phone or emulator)\n";
const ALL: &str = "android,ios,mac,linux,windows";

#[test]
fn next_steps_fit_the_machine() {
    let cases: [(Os, &str, &[&str]); 15] = [
        (Os::Linux, ALL, &[LINUX, PHONE]),
        (Os::Linux, "linux", &[LINUX]),
        (Os::Linux, "android,windows", &[PHONE]),
        (Os::Linux, "android,ios,mac", &[PHONE]),
        (Os::Windows, ALL, &[WINDOWS, PHONE]),
        (Os::Windows, "windows", &[WINDOWS]),
        (Os::Windows, "android,linux", &[PHONE]),
        (Os::MacOs, ALL, &[MAC, SIMULATOR, PHONE]),
        (Os::MacOs, "android,ios,mac", &[MAC, SIMULATOR, PHONE]),
        (Os::MacOs, "mac,linux", &[MAC]),
        (Os::MacOs, "ios", &[SIMULATOR]),
        (Os::MacOs, "android,ios", &[SIMULATOR, PHONE]),
        (Os::MacOs, "android", &[PHONE]),
        (Os::Linux, "android", &[PHONE]),
        (Os::Windows, "android", &[PHONE]),
    ];
    for (os, list, steps) in cases {
        assert_eq!(
            printed_steps(os, list),
            format!("{DOCTOR}{}", steps.concat()),
            "{os:?} {list}"
        );
    }
}

#[test]
fn no_step_builds_what_the_machine_cannot() {
    for (os, list, place) in [
        (Os::Linux, "windows", "Windows"),
        (Os::Linux, "ios,mac", "a Mac"),
        (Os::Windows, "linux", "Linux"),
        (Os::MacOs, "linux", "Linux"),
        (Os::MacOs, "linux,windows", "Linux or Windows"),
        (Os::Linux, "ios,windows", "a Mac or Windows"),
    ] {
        assert_eq!(
            printed_steps(os, list),
            format!(
                "{DOCTOR}  cargo test  (the app's tests)\nThis machine builds the app for \
                 none of its platforms: build it on {place}.\n"
            ),
            "{os:?} {list}"
        );
    }
}

#[test]
fn an_apple_only_manifest_reads_back() {
    let mut fake = machine(Os::MacOs, 0);
    make_app(&with_platforms("mac"), false, &fake).expect("created");
    fake.current_folder("/work/hello/crates/hello");
    let settings = read_apple(&fake, &app_root(Os::MacOs))
        .expect("read")
        .expect("an Apple file");
    assert_eq!(settings.platforms.apple_list(), "mac");
    assert_eq!(settings.id, "com.example.hello");
    assert!(!has(&fake, Os::MacOs, "framebind-app.properties"));
    let refused = find(&fake).expect_err("the Android commands refuse it");
    assert_eq!(refused.outcome(), Outcome::Setup);
}

/// Only a crate the app holds has a line, since cargo warns about any other: the JNI crates and the
/// Android host for an Android app alone.
#[test]
fn the_sized_crates_follow_the_platforms() {
    let every_app = [
        "accesskit",
        "accesskit_consumer",
        "framebind-host",
        "framebind-widgets",
    ];
    let android = [
        "combine",
        "framebind-accesskit-android",
        "framebind-android",
        "jni",
    ];
    for (list, has_android) in [
        ("android", true),
        ("ios", false),
        ("mac", false),
        ("linux", false),
        ("windows", false),
        ("android,ios,mac,linux,windows", true),
    ] {
        let fake = machine(Os::Linux, 0);
        make_app(&with_platforms(list), false, &fake).expect("created");
        let files = written_files(&fake, Os::Linux);
        let (_, manifest) = files
            .iter()
            .find(|(path, _)| path == "Cargo.toml")
            .expect("the workspace file");
        let text = std::str::from_utf8(manifest).expect("a text file");
        let sized: Vec<&str> = text
            .lines()
            .filter_map(|line| {
                line.strip_prefix("[profile.release.package.")?
                    .strip_suffix(']')
            })
            .collect();
        let android = if has_android { &android[..] } else { &[] };
        assert_eq!(sized, [&every_app, android].concat(), "{list}");
        assert!(!text.ends_with("\n\n"), "{list}");
    }
}
