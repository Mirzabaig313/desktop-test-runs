//! The platforms an app builds for: the rules of a list of them, as `--platforms` takes it, and as
//! `apple.platforms` of `framebind-apple.properties` and `desktop.platforms` of
//! `framebind-desktop.properties` hold their parts.

use crate::project::platforms::Platforms;

/// The platforms in the order of the words: android, ios, mac, linux, windows.
fn flags(platforms: Platforms) -> [bool; 5] {
    [
        platforms.android,
        platforms.ios,
        platforms.mac,
        platforms.linux,
        platforms.windows,
    ]
}

#[test]
fn the_five_words_parse_in_any_order() {
    let cases = [
        ("android", [true, false, false, false, false]),
        ("ios", [false, true, false, false, false]),
        ("mac", [false, false, true, false, false]),
        ("linux", [false, false, false, true, false]),
        ("windows", [false, false, false, false, true]),
        ("android,ios", [true, true, false, false, false]),
        ("mac,android", [true, false, true, false, false]),
        ("windows,ios", [false, true, false, false, true]),
        ("windows,linux", [false, false, false, true, true]),
        ("mac,ios,android", [true, true, true, false, false]),
        ("windows,linux,mac,ios,android", [true; 5]),
        ("linux,android,windows,ios,mac", [true; 5]),
    ];
    for (list, expected) in cases {
        let parsed = Platforms::parse(list).unwrap_or_else(|| panic!("{list} parses"));
        assert_eq!(flags(parsed), expected, "{list}");
    }
}

#[test]
fn a_list_that_is_not_one_is_refused() {
    for list in [
        "",
        ",",
        "android,",
        ",android",
        "android,,ios",
        "android, ios",
        " android",
        "android ",
        "Android",
        "iOS",
        "Windows",
        "win",
        "web",
        "desktop",
        "android,android",
        "ios,mac,ios",
        "linux,windows,linux",
        "android;ios",
        "all",
    ] {
        assert_eq!(Platforms::parse(list), None, "{list:?}");
    }
}

#[test]
fn all_holds_five_platforms() {
    assert_eq!(flags(Platforms::ALL), [true; 5]);
    assert_eq!(Platforms::ALL.list(), "android,ios,mac,linux,windows");
    assert_eq!(flags(Platforms::NONE), [false; 5]);
}

#[test]
fn the_list_is_written_in_one_order() {
    for (given, written) in [
        ("mac,ios,android", "android,ios,mac"),
        ("mac,ios", "ios,mac"),
        ("windows,linux,android", "android,linux,windows"),
    ] {
        assert_eq!(
            Platforms::parse(given).expect("parses").list(),
            written,
            "{given}"
        );
    }
}

#[test]
fn only_ios_or_mac_makes_an_apple_app() {
    assert!(Platforms::ALL.apple());
    assert!(Platforms::parse("android,mac").expect("parses").apple());
    assert!(Platforms::parse("ios").expect("parses").apple());
    assert!(!Platforms::parse("android").expect("parses").apple());
    assert!(!Platforms::parse("linux,windows").expect("parses").apple());
}

#[test]
fn only_linux_or_windows_makes_a_desktop_app() {
    assert!(Platforms::ALL.desktop());
    for list in ["linux", "windows", "android,linux"] {
        assert!(Platforms::parse(list).expect("parses").desktop(), "{list}");
    }
    let phones = Platforms::parse("android,ios,mac").expect("parses");
    assert!(!phones.desktop(), "the Mac's half is Apple's");
}

#[test]
fn each_part_is_written_alone() {
    for (list, apple, desktop) in [
        ("android,ios,mac,linux,windows", "ios,mac", "linux,windows"),
        ("mac,ios", "ios,mac", ""),
        ("android,mac,windows", "mac", "windows"),
        ("linux", "", "linux"),
        ("android", "", ""),
    ] {
        let platforms = Platforms::parse(list).expect("parses");
        assert_eq!(platforms.apple_list(), apple, "{list}");
        assert_eq!(platforms.desktop_list(), desktop, "{list}");
    }
}

#[test]
fn an_apple_list_holds_ios_and_mac_only() {
    for (list, [ios, mac]) in [
        ("ios", [true, false]),
        ("mac", [false, true]),
        ("ios,mac", [true, true]),
        ("mac,ios", [true, true]),
    ] {
        let parsed = Platforms::parse_apple(list).unwrap_or_else(|| panic!("{list}"));
        assert_eq!(flags(parsed), [false, ios, mac, false, false], "{list}");
    }
    for list in [
        "",
        "android",
        "android,ios",
        "ios,android",
        "ios,linux",
        "windows",
        "ios,ios",
        "ios,",
        "iOS",
        "ios, mac",
        "all",
    ] {
        assert_eq!(Platforms::parse_apple(list), None, "{list:?}");
    }
}

#[test]
fn a_desktop_list_holds_linux_and_windows_only() {
    for (list, [linux, windows]) in [
        ("linux", [true, false]),
        ("windows", [false, true]),
        ("windows,linux", [true, true]),
    ] {
        let parsed = Platforms::parse_desktop(list).unwrap_or_else(|| panic!("{list}"));
        assert_eq!(
            flags(parsed),
            [false, false, false, linux, windows],
            "{list}"
        );
    }
    for list in ["", "android", "linux,mac", "ios,windows", "linux,linux"] {
        assert_eq!(Platforms::parse_desktop(list), None, "{list:?}");
    }
}
