//! Which prefixes there are, and which slot a name is.

use std::panic::catch_unwind;

use super::{MAX_NOTICE_NAMES, Names};

const NAMES: Names = Names::new("dev.framebind.live_update.", 4);

fn is_refused(prefix: &'static str, count: usize) -> bool {
    catch_unwind(|| Names::new(prefix, count)).is_err()
}

#[test]
fn a_prefix_has_one_form() {
    for prefix in ["dev.framebind.a.", "dev.framebind.live_update2."] {
        assert!(!is_refused(prefix, 1), "{prefix}");
    }
    for prefix in [
        "",
        ".",
        "dev.framebind.",
        "dev.framebind..",
        "dev.framebind.live_update",
        "dev.framebind.live_update.4.",
        "dev.framebind.Live.",
        "dev.framebind.live-update.",
        "dev.framebind.li\u{e9}.",
        "dev.framebinds.live.",
        "org.example.live_update.",
    ] {
        assert!(is_refused(prefix, 1), "{prefix}");
    }
}

#[test]
fn a_plugin_has_a_bounded_number() {
    assert!(is_refused("dev.framebind.a.", 0));
    assert!(!is_refused("dev.framebind.a.", MAX_NOTICE_NAMES));
    assert!(is_refused("dev.framebind.a.", MAX_NOTICE_NAMES + 1));
}

#[test]
fn a_name_is_its_prefix_and_slot() {
    assert_eq!(
        NAMES.name(3).as_deref(),
        Some("dev.framebind.live_update.3")
    );
    assert_eq!(NAMES.name(4), None);
    assert_eq!(NAMES.run_key(), "dev.framebind.live_update.run");
    assert_eq!(NAMES.number_key(), "dev.framebind.live_update.post");
    assert_eq!(NAMES.place_key(), "dev.framebind.live_update.place");
    assert_eq!(NAMES.thread("a"), "dev.framebind.live_update.thread.a");
}

#[test]
fn only_a_whole_name_has_a_slot() {
    let slot = |name: &str| NAMES.slot(|of| of == name);
    assert_eq!(slot("dev.framebind.live_update.0"), Some(0));
    assert_eq!(slot("dev.framebind.live_update.3"), Some(3));
    for name in [
        "",
        "3",
        "dev.framebind.live_update.",
        "dev.framebind.live_update.4",
        "dev.framebind.live_update.03",
        "dev.framebind.live_update.3 ",
        "dev.framebind.live_update.run",
        "dev.framebind.other.3",
    ] {
        assert_eq!(slot(name), None, "{name}");
    }
}
