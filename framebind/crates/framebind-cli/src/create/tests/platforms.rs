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
    let cases = [
        ("android", [true, false, false]),
        ("ios", [false, true, false]),
        ("mac", [false, false, true]),
        ("android,ios", [true, true, false]),
        ("mac,android", [true, false, true]),
        ("ios,mac", [false, true, true]),
        ("android,ios,mac", [true, true, true]),
    ];
    for (list, [android, ios, mac]) in cases {
        let fake = machine(Os::MacOs, 0);
        make_app(&with_platforms(list), false, &fake).expect("created");
        let os = Os::MacOs;
        assert!(has(&fake, os, "Cargo.toml"), "{list}");
        assert_eq!(
            has(&fake, os, "framebind-app.properties"),
            android,
            "{list}"
        );
        assert_eq!(
            has(&fake, os, "framebind-apple.properties"),
            ios || mac,
            "{list}"
        );
        assert!(has(&fake, os, "crates/hello/src/lib.rs"), "{list}");
        assert_eq!(has(&fake, os, "android/gradlew"), android, "{list}");
        assert_eq!(
            has(&fake, os, "crates/hello-android/src/lib.rs"),
            android,
            "{list}"
        );
        let apple = ios || mac;
        assert_eq!(
            has(&fake, os, "crates/hello-apple/src/lib.rs"),
            apple,
            "{list}"
        );
        assert_eq!(
            has(&fake, os, "apple/App/PrivacyInfo.xcprivacy"),
            apple,
            "{list}"
        );
        assert_eq!(
            has(&fake, os, "apple/FramebindHost/VERSION"),
            apple,
            "{list}"
        );
        assert_eq!(has(&fake, os, "apple/App/iOS/Info.plist"), ios, "{list}");
        assert_eq!(has(&fake, os, "apple/App/macOS/Info.plist"), mac, "{list}");
    }
}

#[test]
fn no_platforms_option_means_all_three() {
    let fake = machine(Os::MacOs, 0);
    make_app(&options("hello", true), false, &fake).expect("created");
    for file in [
        "android/gradlew",
        "apple/App/iOS/Info.plist",
        "apple/App/macOS/Info.plist",
    ] {
        assert!(has(&fake, Os::MacOs, file), "{file}");
    }
}

#[test]
fn a_bad_platforms_list_writes_nothing() {
    for list in [
        "",
        "windows",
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
            Some("--platforms takes android, ios and mac joined by commas, each at most once"),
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
    for list in ["android", "ios", "mac", "ios,mac"] {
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
fn written_files(fake: &FakeSystem, os: Os) -> Vec<(String, Vec<u8>)> {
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

#[test]
fn next_steps_name_commands_that_work() {
    for (list, run) in [
        ("ios,mac", "  framebind run mac\n"),
        ("mac", "  framebind run mac\n"),
        ("ios", "  framebind run ios-sim\n"),
        ("android", "  framebind run\n"),
        ("android,ios", "  framebind run\n"),
        ("android,ios,mac", "  framebind run\n"),
    ] {
        let fake = machine(Os::MacOs, 0);
        let printed = make_app(&with_platforms(list), false, &fake).expect("created");
        assert!(
            printed.ends_with(&format!("  framebind doctor\n{run}")),
            "{list}: {printed}"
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
