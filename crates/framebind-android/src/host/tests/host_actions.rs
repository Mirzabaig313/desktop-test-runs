//! The host actions as `nativeTakeRequest` hands them to Kotlin: an app's call becomes one
//! request with its kind, its numbers and, for a link or a share, its text.

use super::*;
use framebind_core::{Haptic, haptic, open_app_settings, open_url, share_text};

/// A host whose app is one plain element, with nothing queued.
fn plain_host() -> Host {
    let mut host = host_with(AppConfig::new(|| |cx: &mut BuildCx| cx.element())).0;
    drop(drain(&mut host));
    host
}

#[test]
fn an_open_url_carries_its_text() {
    let mut host = plain_host();
    let url = "https://example.org/a?b=c";
    host.core.app.update(|| open_url(url)).expect("a good link");
    assert_eq!(
        drain(&mut host),
        [request_of(ime::REQUEST_OPEN_URL, [0; 4], Some(url.into()))]
    );
}

#[test]
fn a_share_carries_its_text() {
    let mut host = plain_host();
    host.core
        .app
        .update(|| share_text("two\nlines"))
        .expect("a good text");
    assert_eq!(
        drain(&mut host),
        [request_of(
            ime::REQUEST_SHARE_TEXT,
            [0; 4],
            Some("two\nlines".into())
        )]
    );
}

#[test]
fn a_haptic_carries_its_kind_number() {
    let mut host = plain_host();
    let kinds = [
        (Haptic::Tap, ime::HAPTIC_TAP),
        (Haptic::LongPress, ime::HAPTIC_LONG_PRESS),
        (Haptic::Selection, ime::HAPTIC_SELECTION),
        (Haptic::ToggleOn, ime::HAPTIC_TOGGLE_ON),
        (Haptic::ToggleOff, ime::HAPTIC_TOGGLE_OFF),
        (Haptic::Confirm, ime::HAPTIC_CONFIRM),
        (Haptic::Reject, ime::HAPTIC_REJECT),
        (Haptic::Threshold, ime::HAPTIC_THRESHOLD),
    ];
    for (kind, number) in kinds {
        host.core.app.update(|| haptic(kind));
        let requests = drain(&mut host);
        assert_eq!(requests.len(), 1, "{kind:?}");
        assert_eq!(requests[0].kind, ime::REQUEST_HAPTIC, "{kind:?}");
        assert_eq!(
            requests[0].numbers()[ime::SLOT_HAPTIC_KIND],
            number,
            "{kind:?}"
        );
        assert_eq!(requests[0].text, None, "{kind:?}");
    }
}

#[test]
fn the_settings_request_carries_nothing() {
    let mut host = plain_host();
    host.core
        .app
        .update(open_app_settings)
        .expect("in the foreground");
    assert_eq!(
        drain(&mut host),
        [request_of(ime::REQUEST_OPEN_APP_SETTINGS, [0; 4], None)]
    );
}

/// In the background the app's calls queue nothing the host could hand over.
#[test]
fn a_background_host_takes_no_action() {
    let mut host = plain_host();
    host.foreground(false);
    drop(drain(&mut host));
    let refused = host.core.app.update(|| {
        haptic(Haptic::Tap);
        (
            open_url("https://example.org"),
            share_text("x"),
            open_app_settings(),
        )
    });
    let background = Err(framebind_core::ActionError::Background);
    assert_eq!(refused, (background, background, background));
    assert!(drain(&mut host).is_empty(), "nothing to take");
}
