//! The platforms an app builds for: the rules of a list of them, as `--platforms` takes it and as
//! `apple.platforms` of `framebind-apple.properties` holds its Apple part.

use crate::project::platforms::Platforms;

fn flags(platforms: Platforms) -> [bool; 3] {
    [platforms.android, platforms.ios, platforms.mac]
}

#[test]
fn each_subset_parses_in_any_order() {
    let cases = [
        ("android", [true, false, false]),
        ("ios", [false, true, false]),
        ("mac", [false, false, true]),
        ("android,ios", [true, true, false]),
        ("mac,android", [true, false, true]),
        ("ios,mac", [false, true, true]),
        ("mac,ios,android", [true, true, true]),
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
        "windows",
        "android,android",
        "ios,mac,ios",
        "android;ios",
        "all",
    ] {
        assert_eq!(Platforms::parse(list), None, "{list:?}");
    }
}

#[test]
fn the_list_is_written_in_one_order() {
    assert_eq!(Platforms::ALL.list(), "android,ios,mac");
    let reversed = Platforms::parse("mac,ios,android").expect("parses");
    assert_eq!(reversed.list(), "android,ios,mac");
    assert_eq!(
        Platforms::parse("mac,ios").expect("parses").list(),
        "ios,mac"
    );
}

#[test]
fn only_ios_or_mac_makes_an_apple_app() {
    assert!(Platforms::ALL.apple());
    assert!(Platforms::parse("android,mac").expect("parses").apple());
    assert!(Platforms::parse("ios").expect("parses").apple());
    assert!(!Platforms::parse("android").expect("parses").apple());
}

#[test]
fn the_apple_part_is_written_without_android() {
    for (list, written) in [
        ("android,ios,mac", "ios,mac"),
        ("mac,ios", "ios,mac"),
        ("android,mac", "mac"),
        ("ios", "ios"),
    ] {
        let platforms = Platforms::parse(list).expect("parses");
        assert_eq!(platforms.apple_list(), written, "{list}");
    }
}

#[test]
fn an_apple_list_holds_ios_and_mac_only() {
    for (list, expected) in [
        ("ios", [false, true, false]),
        ("mac", [false, false, true]),
        ("ios,mac", [false, true, true]),
        ("mac,ios", [false, true, true]),
    ] {
        let parsed = Platforms::parse_apple(list).unwrap_or_else(|| panic!("{list}"));
        assert_eq!(flags(parsed), expected, "{list}");
    }
    for list in [
        "",
        "android",
        "android,ios",
        "ios,android",
        "ios,ios",
        "ios,",
        "iOS",
        "ios, mac",
        "all",
    ] {
        assert_eq!(Platforms::parse_apple(list), None, "{list:?}");
    }
}
