//! The host actions through the exports: what the app asks for reaches the shell with its code, a
//! link's and a share's text is handed out once and wiped, and none comes in the background.

use framebind_core::{ActionError, Haptic, haptic, open_app_settings, open_url, share_text};

use super::input::take_all;
use super::*;
use crate::codes::{
    HAPTIC_REJECT, REQUEST_HAPTIC, REQUEST_OPEN_APP_SETTINGS, REQUEST_OPEN_URL, REQUEST_SHARE_TEXT,
};
use crate::ime::{WireRequest, wipes};

/// Runs `f` as the app's own code.
fn in_app<R>(host: i64, f: impl FnOnce() -> R) -> R {
    host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .update(f)
}

fn take(host: i64) -> Option<WireRequest> {
    host_of(host).expect("a live host").take_request()
}

/// The held text through the export, into a buffer of `units`.
fn held_text(host: i64, units: usize) -> Option<String> {
    let mut out = vec![0_u16; units];
    // SAFETY: `out` is live for the call, with the capacity given.
    let written = unsafe { framebind_host_request_text(host, out.as_mut_ptr(), out.len()) };
    let written = usize::try_from(written).ok()?;
    String::from_utf16(&out[..written]).ok()
}

#[test]
fn links_and_shares_hand_out_their_text() {
    let host = new_host();
    take_all(host);
    in_app(host, || open_url("HTTPS://example.org/A")).expect("queued");
    let link = take(host).expect("a request");
    assert_eq!((link.kind, link.text_units), (REQUEST_OPEN_URL, 21));
    assert_eq!(
        held_text(host, 21).as_deref(),
        Some("https://example.org/A")
    );
    assert_eq!(held_text(host, 21), None, "handed out once");

    in_app(host, || share_text("a\u{1f600}")).expect("queued");
    let share = take(host).expect("a request");
    assert_eq!((share.kind, share.text_units), (REQUEST_SHARE_TEXT, 3));
    let before = wipes();
    assert!(take(host).is_none());
    assert_eq!(wipes() - before, 1, "a text not fetched is wiped");
    assert_eq!(held_text(host, 3), None);
    framebind_host_destroy(host);
}

#[test]
fn a_haptic_and_the_settings_reach_the_shell() {
    let host = new_host();
    take_all(host);
    in_app(host, || {
        haptic(Haptic::Reject);
        open_app_settings().expect("queued");
    });
    let taken = take_all(host);
    assert_eq!(taken.len(), 2);
    assert_eq!(taken[0].kind, REQUEST_HAPTIC);
    assert_eq!(taken[0].numbers, [HAPTIC_REJECT, 0, 0, 0]);
    assert_eq!(taken[1].kind, REQUEST_OPEN_APP_SETTINGS);
    framebind_host_destroy(host);
}

/// All four kinds wait when the app goes to the background: none reaches the shell, and no text is
/// held for it. That core wipes the link's and the share's text as it drops them is seen in
/// `framebind-test`'s `host_actions` tests, which own a spying allocator.
#[test]
fn no_host_action_comes_in_the_background() {
    const ACTIONS: [i32; 4] = [
        REQUEST_OPEN_URL,
        REQUEST_SHARE_TEXT,
        REQUEST_HAPTIC,
        REQUEST_OPEN_APP_SETTINGS,
    ];
    let host = new_host();
    take_all(host);
    let ask = || {
        haptic(Haptic::Tap);
        [
            open_url("https://example.org"),
            share_text("x"),
            open_app_settings(),
        ]
    };
    assert_eq!(in_app(host, ask), [Ok(()); 3], "all four wait");
    framebind_host_foreground(host, false);
    let taken = take_all(host);
    for kind in ACTIONS {
        assert!(taken.iter().all(|r| r.kind != kind), "kind {kind}");
    }
    assert_eq!(held_text(host, 32), None);
    assert_eq!(in_app(host, ask), [Err(ActionError::Background); 3]);
    let taken = take_all(host);
    assert!(taken.iter().all(|r| !ACTIONS.contains(&r.kind)));
    framebind_host_destroy(host);
}
