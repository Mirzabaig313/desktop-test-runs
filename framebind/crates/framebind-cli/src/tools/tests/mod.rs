//! The lookups, each for every operating system, through the fake system.
//!
//! Windows paths are written in Windows form (`C:\a\bin`) and joined with the same `Path::join`
//! the lookups use, so the expected path and the fake's file are one key on the Mac and on
//! Windows alike.

mod windows;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::{
    adb, apple_tool, batch_name, cargo, cargo_ndk, check_batch_argument, curl, exe_name, gradlew,
    home, is_absolute_entry, java, ndk, plist_buddy, rust_probe, rustup, sdkmanager, security,
    split_path_list, xcode_select, xcodebuild, xcrun, zipalign,
};
use crate::exit::Outcome;
use crate::pins::{BUILD_TOOLS_VERSION, NDK_VERSION};
use crate::system::Os;
use crate::system::fake::{FakeSystem, non_utf8_argument};

/// Two absolute `PATH` folders, a home folder and an SDK folder in `os`'s own form.
struct Places {
    first: &'static str,
    second: &'static str,
    home: &'static str,
    sdk: &'static str,
}

fn places(os: Os) -> Places {
    match os {
        Os::MacOs | Os::Linux => Places {
            first: "/opt/first/bin",
            second: "/opt/second/bin",
            home: "/home/me",
            sdk: "/opt/android-sdk",
        },
        Os::Windows => Places {
            first: r"C:\first\bin",
            second: r"D:\second\bin",
            home: r"C:\Users\me",
            sdk: r"C:\Users\me\AppData\Local\Android\Sdk",
        },
    }
}

/// `entries` joined into a `PATH` value with `os`'s separator.
fn path_value(os: Os, entries: &[&str]) -> String {
    let separator = if os == Os::Windows { ";" } else { ":" };
    entries.join(separator)
}

/// The tool `name` in `folder`, with `os`'s executable name.
fn tool(os: Os, folder: &str, name: &str) -> PathBuf {
    Path::new(folder).join(exe_name(os, name))
}

fn home_cargo(os: Os) -> PathBuf {
    Path::new(places(os).home)
        .join(".cargo")
        .join("bin")
        .join(exe_name(os, "cargo"))
}

/// A fake on `os` with `HOME` set and `PATH` set to `entries`.
fn fake_with_path(os: Os, entries: &[&str]) -> FakeSystem {
    let mut fake = FakeSystem::new(os);
    fake.variable("HOME", places(os).home)
        .variable("PATH", &path_value(os, entries));
    fake
}

#[test]
fn cargo_on_the_path_is_found_first() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &[at.first, at.second]);
        fake.folder(Path::new(at.first))
            .executable(&tool(os, at.second, "cargo"))
            .executable(&home_cargo(os));
        assert_eq!(cargo(&fake), Some(tool(os, at.second, "cargo")), "{os:?}");
    }
}

#[test]
fn cargo_in_the_home_folder_is_the_fallback() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &[at.first]);
        assert_eq!(cargo(&fake), None, "{os:?}");
        fake.executable(&home_cargo(os));
        assert_eq!(cargo(&fake), Some(home_cargo(os)), "{os:?}");
    }
}

#[test]
fn a_relative_path_entry_is_skipped() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &["bin", ".", at.first]);
        fake.executable(&tool(os, "bin", "cargo"))
            .executable(&tool(os, ".", "cargo"));
        assert_eq!(cargo(&fake), None, "{os:?}");
        fake.executable(&home_cargo(os));
        assert_eq!(cargo(&fake), Some(home_cargo(os)), "{os:?}");
    }
}

#[test]
fn an_empty_path_entry_is_skipped() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &["", at.first, ""]);
        fake.executable(&tool(os, "", "cargo"));
        assert_eq!(cargo(&fake), None, "{os:?}");
        fake.executable(&home_cargo(os));
        assert_eq!(cargo(&fake), Some(home_cargo(os)), "{os:?}");
    }
}

#[test]
fn a_file_without_the_executable_bit_is_skipped() {
    for os in [Os::MacOs, Os::Linux] {
        let at = places(os);
        let mut fake = fake_with_path(os, &[at.first]);
        fake.file(&tool(os, at.first, "cargo"), b"");
        assert_eq!(cargo(&fake), None, "{os:?}");
    }
    // Windows has no executable bit: a file that exists runs.
    let at = places(Os::Windows);
    let mut fake = fake_with_path(Os::Windows, &[at.first]);
    fake.file(&tool(Os::Windows, at.first, "cargo"), b"");
    assert_eq!(cargo(&fake), Some(tool(Os::Windows, at.first, "cargo")));
}

#[test]
fn windows_looks_for_cargo_exe() {
    assert_eq!(exe_name(Os::Windows, "cargo"), "cargo.exe");
    assert_eq!(exe_name(Os::MacOs, "cargo"), "cargo");
    assert_eq!(exe_name(Os::Linux, "cargo"), "cargo");
    let at = places(Os::Windows);
    let mut fake = fake_with_path(Os::Windows, &[at.first]);
    fake.executable(&Path::new(at.first).join("cargo"));
    assert_eq!(cargo(&fake), None);
    fake.executable(&Path::new(at.first).join("cargo.exe"));
    assert_eq!(cargo(&fake), Some(Path::new(at.first).join("cargo.exe")));
    // On macOS and Linux a cargo.exe is not cargo.
    let unix = places(Os::MacOs);
    let mut fake = fake_with_path(Os::MacOs, &[unix.first]);
    fake.executable(&Path::new(unix.first).join("cargo.exe"));
    assert_eq!(cargo(&fake), None);
}

#[test]
fn windows_splits_the_path_on_semicolons() {
    assert_eq!(
        split_path_list(Os::Windows, r"C:\a\bin;D:\b\bin;"),
        [r"C:\a\bin", r"D:\b\bin", ""]
    );
    assert_eq!(split_path_list(Os::MacOs, "/a:/b"), ["/a", "/b"]);
    assert_eq!(split_path_list(Os::Linux, "/a;b:/c"), ["/a;b", "/c"]);
    let at = places(Os::Windows);
    let mut fake = fake_with_path(Os::Windows, &[at.first, at.second]);
    fake.executable(&tool(Os::Windows, at.second, "cargo"));
    assert_eq!(cargo(&fake), Some(tool(Os::Windows, at.second, "cargo")));
}

#[test]
fn a_drive_letter_entry_is_absolute_on_windows() {
    for entry in [r"C:\bin", "C:/bin", r"z:\", r"D:\Program Files\x"] {
        assert!(is_absolute_entry(Os::Windows, entry), "{entry}");
        assert!(!is_absolute_entry(Os::MacOs, entry), "{entry}");
        assert!(!is_absolute_entry(Os::Linux, entry), "{entry}");
    }
    for entry in ["/usr/bin", "/"] {
        assert!(is_absolute_entry(Os::MacOs, entry), "{entry}");
        assert!(is_absolute_entry(Os::Linux, entry), "{entry}");
    }
}

#[test]
fn a_drive_relative_entry_is_skipped_on_windows() {
    for entry in [
        "C:bin", "C:", r"\bin", "/bin", "bin", "", "1:/bin", r"CD:\bin",
    ] {
        assert!(!is_absolute_entry(Os::Windows, entry), "{entry}");
    }
    let mut fake = fake_with_path(Os::Windows, &["C:bin"]);
    fake.executable(&tool(Os::Windows, "C:bin", "cargo"));
    assert_eq!(cargo(&fake), None);
    fake.executable(&home_cargo(Os::Windows));
    assert_eq!(cargo(&fake), Some(home_cargo(Os::Windows)));
}

#[test]
fn a_unc_entry_is_absolute_on_windows() {
    for entry in [r"\\server\share\bin", "//server/share/bin", r"\\?\C:\bin"] {
        assert!(is_absolute_entry(Os::Windows, entry), "{entry}");
    }
    assert!(!is_absolute_entry(Os::MacOs, r"\\server\share"));
    assert!(!is_absolute_entry(Os::Linux, r"\\server\share"));
}

#[test]
fn windows_home_falls_back_to_userprofile() {
    let mut fake = FakeSystem::new(Os::Windows);
    fake.variable("USERPROFILE", r"C:\Users\me");
    assert_eq!(home(&fake), Some(PathBuf::from(r"C:\Users\me")));
    fake.variable("HOME", "");
    assert_eq!(home(&fake), Some(PathBuf::from(r"C:\Users\me")));
    fake.executable(&home_cargo(Os::Windows));
    assert_eq!(cargo(&fake), Some(home_cargo(Os::Windows)));
    fake.variable("HOME", r"D:\home");
    assert_eq!(home(&fake), Some(PathBuf::from(r"D:\home")));
    // macOS and Linux read HOME only.
    for os in [Os::MacOs, Os::Linux] {
        let mut fake = FakeSystem::new(os);
        fake.variable("USERPROFILE", "/home/me");
        assert_eq!(home(&fake), None, "{os:?}");
        fake.variable("HOME", "");
        assert_eq!(home(&fake), None, "{os:?}");
    }
}

#[test]
fn a_relative_home_is_skipped() {
    for os in Os::ALL {
        let mut fake = FakeSystem::new(os);
        fake.variable("HOME", "me");
        assert_eq!(home(&fake), None, "{os:?}");
    }
}

#[test]
fn cargo_ndk_must_sit_beside_cargo() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &[at.first, at.second]);
        let found_cargo = tool(os, at.first, "cargo");
        fake.executable(&found_cargo)
            .executable(&tool(os, at.second, "cargo-ndk"));
        assert_eq!(cargo_ndk(&fake, &found_cargo), None, "{os:?}");
        fake.executable(&tool(os, at.first, "cargo-ndk"));
        assert_eq!(
            cargo_ndk(&fake, &found_cargo),
            Some(tool(os, at.first, "cargo-ndk")),
            "{os:?}"
        );
    }
}

#[test]
fn rustup_comes_from_cargos_folder_first() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &[at.second]);
        let found_cargo = tool(os, at.first, "cargo");
        fake.executable(&tool(os, at.second, "rustup"));
        assert_eq!(
            rustup(&fake, Some(&found_cargo)),
            Some(tool(os, at.second, "rustup")),
            "{os:?}"
        );
        assert_eq!(
            rustup(&fake, None),
            Some(tool(os, at.second, "rustup")),
            "{os:?}"
        );
        fake.executable(&tool(os, at.first, "rustup"));
        assert_eq!(
            rustup(&fake, Some(&found_cargo)),
            Some(tool(os, at.first, "rustup")),
            "{os:?}"
        );
    }
}

#[test]
fn java_home_comes_before_the_path() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &[at.first]);
        let java_home = Path::new(at.home).join("jdk");
        fake.executable(&tool(os, at.first, "java"));
        assert_eq!(java(&fake), Some(tool(os, at.first, "java")), "{os:?}");
        fake.variable("JAVA_HOME", java_home.to_str().expect("an ASCII path"));
        assert_eq!(java(&fake), Some(tool(os, at.first, "java")), "{os:?}");
        let home_java = java_home.join("bin").join(exe_name(os, "java"));
        fake.executable(&home_java);
        assert_eq!(java(&fake), Some(home_java), "{os:?}");
    }
}

#[test]
fn a_relative_java_home_is_skipped() {
    for os in Os::ALL {
        let mut fake = fake_with_path(os, &[]);
        fake.variable("JAVA_HOME", "jdk")
            .executable(&Path::new("jdk").join("bin").join(exe_name(os, "java")));
        assert_eq!(java(&fake), None, "{os:?}");
    }
}

#[test]
fn curl_comes_from_the_path() {
    for os in Os::ALL {
        let at = places(os);
        let mut fake = fake_with_path(os, &[at.first, at.second]);
        assert_eq!(curl(&fake), None, "{os:?}");
        fake.executable(&tool(os, at.second, "curl"));
        assert_eq!(curl(&fake), Some(tool(os, at.second, "curl")), "{os:?}");
    }
}

#[test]
fn the_mac_tools_come_from_the_absolute_path_entries() {
    type Lookup = fn(&dyn crate::system::System) -> Option<PathBuf>;
    let lookups: [(&str, Lookup); 4] = [
        ("xcode-select", xcode_select),
        ("xcodebuild", xcodebuild),
        ("xcrun", xcrun),
        ("security", security),
    ];
    for os in Os::ALL {
        let at = places(os);
        for (name, lookup) in lookups {
            let mut fake = fake_with_path(os, &["bin", at.first, at.second]);
            assert_eq!(lookup(&fake), None, "{os:?} {name}");
            // A relative entry is skipped, and the first absolute entry that has it wins.
            fake.executable(&tool(os, "bin", name))
                .executable(&tool(os, at.second, name));
            assert_eq!(
                lookup(&fake),
                Some(tool(os, at.second, name)),
                "{os:?} {name}"
            );
            fake.executable(&tool(os, at.first, name));
            assert_eq!(
                lookup(&fake),
                Some(tool(os, at.first, name)),
                "{os:?} {name}"
            );
        }
    }
}

#[test]
fn adb_comes_from_the_sdk_first() {
    for os in Os::ALL {
        let at = places(os);
        let sdk = Path::new(at.sdk);
        let mut fake = fake_with_path(os, &[at.first]);
        fake.executable(&tool(os, at.first, "adb"));
        assert_eq!(
            adb(&fake, Some(sdk)),
            Some(tool(os, at.first, "adb")),
            "{os:?}"
        );
        assert_eq!(adb(&fake, None), Some(tool(os, at.first, "adb")), "{os:?}");
        let sdk_adb = sdk.join("platform-tools").join(exe_name(os, "adb"));
        fake.executable(&sdk_adb);
        assert_eq!(adb(&fake, Some(sdk)), Some(sdk_adb), "{os:?}");
    }
}

#[test]
fn zipalign_and_sdkmanager_sit_in_the_sdk() {
    for os in Os::ALL {
        let sdk = Path::new(places(os).sdk);
        let mut fake = FakeSystem::new(os);
        assert_eq!(zipalign(&fake, sdk), None, "{os:?}");
        assert_eq!(sdkmanager(&fake, sdk), None, "{os:?}");
        let found_zipalign = sdk
            .join("build-tools")
            .join(BUILD_TOOLS_VERSION)
            .join(exe_name(os, "zipalign"));
        let found_sdkmanager = sdk
            .join("cmdline-tools")
            .join("latest")
            .join("bin")
            .join(batch_name(os, "sdkmanager"));
        fake.executable(&found_zipalign)
            .executable(&found_sdkmanager);
        assert_eq!(zipalign(&fake, sdk), Some(found_zipalign), "{os:?}");
        assert_eq!(sdkmanager(&fake, sdk), Some(found_sdkmanager), "{os:?}");
    }
    assert_eq!(batch_name(Os::Windows, "sdkmanager"), "sdkmanager.bat");
    assert_eq!(batch_name(Os::Linux, "sdkmanager"), "sdkmanager");
}

#[test]
fn the_ndk_is_found_at_the_pinned_version() {
    for os in Os::ALL {
        let sdk = Path::new(places(os).sdk);
        let mut fake = FakeSystem::new(os);
        fake.folder(&sdk.join("ndk").join("29.0.14206865"));
        assert_eq!(ndk(&fake, sdk), None, "{os:?}");
        let pinned = sdk.join("ndk").join(NDK_VERSION);
        fake.file(&pinned, b"");
        assert_eq!(ndk(&fake, sdk), None, "a file is not the NDK: {os:?}");
        let mut fake = FakeSystem::new(os);
        fake.folder(&pinned);
        assert_eq!(ndk(&fake, sdk), Some(pinned), "{os:?}");
    }
}

#[test]
fn the_wrapper_on_windows_is_the_batch_file() {
    let root = Path::new(r"C:\apps\hello\android");
    let mut fake = FakeSystem::new(Os::Windows);
    fake.file(&root.join("gradlew"), b"#!/bin/sh\n");
    assert_eq!(gradlew(&fake, root), None);
    fake.file(&root.join("gradlew.bat"), b"@echo off\r\n");
    assert_eq!(gradlew(&fake, root), Some(root.join("gradlew.bat")));
    for os in [Os::MacOs, Os::Linux] {
        let root = Path::new("/apps/hello/android");
        let mut fake = FakeSystem::new(os);
        fake.file(&root.join("gradlew.bat"), b"")
            .file(&root.join("gradlew"), b"#!/bin/sh\n");
        assert_eq!(gradlew(&fake, root), None, "not executable: {os:?}");
        fake.executable(&root.join("gradlew"));
        assert_eq!(gradlew(&fake, root), Some(root.join("gradlew")), "{os:?}");
    }
}

#[test]
fn probes_never_install_a_toolchain() {
    let program = Path::new("/home/me/.cargo/bin/cargo");
    let fake = fake_with_path(Os::Linux, &["/usr/bin"]);
    let probe = rust_probe(&fake, program, Path::new("/work"));
    assert_eq!(probe.program(), program);
    assert_eq!(probe.folder(), Path::new("/work"));
    assert!(probe.arguments().is_empty());
    assert!(
        probe
            .variables_set()
            .contains(&("RUSTUP_AUTO_INSTALL".to_owned(), OsString::from("0")))
    );
}

/// The `PATH` value a probe of `program` sets on `fake`.
fn probe_path(fake: &FakeSystem, program: &Path) -> OsString {
    let probe = rust_probe(fake, program, Path::new("/work"));
    let set = probe.variables_set();
    let found = set.iter().find(|(name, _)| name == "PATH");
    found.expect("PATH is set").1.clone()
}

#[test]
fn a_probe_keeps_only_absolute_path_entries() {
    for os in Os::ALL {
        let at = places(os);
        let program = tool(os, at.home, "cargo");
        let fake = fake_with_path(os, &["bin", at.first, "", ".", at.second]);
        let expected = path_value(
            os,
            &[
                program.parent().and_then(Path::to_str).expect("ASCII"),
                at.first,
                at.second,
            ],
        );
        assert_eq!(
            probe_path(&fake, &program),
            OsString::from(expected),
            "{os:?}"
        );
        let empty = FakeSystem::new(os);
        assert_eq!(
            probe_path(&empty, &program),
            program.parent().expect("a folder").as_os_str(),
            "{os:?}"
        );
    }
}

fn refused(argument: &str) -> bool {
    check_batch_argument(OsStr::new(argument)).is_err()
}

#[test]
fn a_percent_sign_is_refused_for_batch() {
    assert!(refused("%PATH%"));
    assert!(refused("-Pa=%"));
}

#[test]
fn a_double_quote_is_refused_for_batch() {
    assert!(refused("a\"b"));
}

#[test]
fn a_caret_is_refused_for_batch() {
    assert!(refused("a^b"));
}

#[test]
fn an_ampersand_is_refused_for_batch() {
    assert!(refused("a&calc"));
}

#[test]
fn a_vertical_bar_is_refused_for_batch() {
    assert!(refused("a|b"));
}

#[test]
fn angle_brackets_are_refused_for_batch() {
    assert!(refused("a<b"));
    assert!(refused("a>b"));
}

#[test]
fn an_exclamation_mark_is_refused_for_batch() {
    assert!(refused("!PATH!"));
}

#[test]
fn a_line_feed_is_refused_for_batch() {
    assert!(refused("a\nb"));
}

#[test]
fn a_carriage_return_is_refused_for_batch() {
    assert!(refused("a\rb"));
}

#[test]
fn a_non_utf8_argument_is_refused_for_batch() {
    assert!(check_batch_argument(&non_utf8_argument()).is_err());
}

#[test]
fn a_semicolon_passes_inside_one_argument() {
    for argument in [
        "platforms;android-36",
        "build-tools;36.0.0",
        "--stacktrace",
        "-Pframebind.abis=arm64-v8a,x86_64",
        r"C:\Users\me\My Apps\hello",
        "",
    ] {
        assert!(!refused(argument), "{argument}");
    }
}

#[test]
fn a_refused_user_argument_exits_64() {
    let refusal = check_batch_argument(OsStr::new("a&b")).expect_err("refused");
    let failure = refusal.user_argument();
    assert_eq!(failure.outcome(), Outcome::BadArguments);
    assert_eq!(
        failure.message(),
        Some(
            "an argument after -- holds a character a batch file cannot take safely \
             (% \" ^ & | < > ! or a line break)"
        )
    );
}

#[test]
fn a_refused_machine_path_exits_2() {
    let refusal = check_batch_argument(OsStr::new("C:\\a&b")).expect_err("refused");
    let failure = refusal.machine_path("the Android SDK folder");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.message(),
        Some(
            "the path of the Android SDK folder holds a character a batch file cannot take \
             safely (% \" ^ & | < > ! or a line break); move it to a path without one"
        )
    );
}

#[test]
fn an_apple_tool_is_found_on_the_path() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.variable("PATH", "relative/bin:/one:/usr/bin")
        .executable(Path::new("relative/bin/codesign"))
        .executable(Path::new("/usr/bin/codesign"));
    assert_eq!(
        apple_tool(&fake, "codesign"),
        Some(PathBuf::from("/usr/bin/codesign"))
    );
    assert_eq!(apple_tool(&fake, "zip"), None);
}

#[test]
fn plist_buddy_is_found_on_the_path_first() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.variable("PATH", "/stub")
        .executable(Path::new("/usr/libexec/PlistBuddy"));
    assert_eq!(
        plist_buddy(&fake),
        Some(PathBuf::from("/usr/libexec/PlistBuddy"))
    );
    fake.executable(Path::new("/stub/PlistBuddy"));
    assert_eq!(plist_buddy(&fake), Some(PathBuf::from("/stub/PlistBuddy")));
    let empty = FakeSystem::new(Os::MacOs);
    assert_eq!(plist_buddy(&empty), None);
}
