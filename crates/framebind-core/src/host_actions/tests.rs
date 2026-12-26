//! The host actions: what each queues, what each refuses and why, the one pending request per
//! kind, the background, and the `Debug` of their requests.

use super::{
    ActionError, Haptic, MAX_SHARE_TEXT_BYTES, MAX_URL_BYTES, URL_SCHEMES, haptic,
    open_app_settings, open_url, share_text,
};
use crate::reactive::Runtime;
use crate::test_support::painter;
use crate::{App, BuildCx, PlatformRequest, clipboard_paste};

/// An app with an empty root, after its first frame.
fn app() -> App {
    let mut app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame");
    // Nothing the start queued (the first frame's keyboard report, if any) is in the way.
    drop(app.take_requests());
    app
}

/// What `open_url(url)` answers inside `app`.
fn open(app: &mut App, url: &str) -> Result<(), ActionError> {
    app.update(|| open_url(url))
}

/// `url`'s open request.
fn open_request(url: &str) -> PlatformRequest {
    PlatformRequest::OpenUrl { url: url.into() }
}

#[test]
fn a_good_link_queues_one_open_request() {
    let mut app = app();
    let url = "https://example.org/a/b?c=d#e";
    assert_eq!(open(&mut app, url), Ok(()));
    let requests = app.take_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests, [open_request(url)]);
    assert!(app.take_requests().is_empty(), "taken once");
}

#[test]
fn every_allowed_scheme_is_queued() {
    let mut app = app();
    for url in [
        "https://example.org",
        "http://example.org",
        "mailto:someone@example.org",
        "tel:+15550100",
    ] {
        assert_eq!(open(&mut app, url), Ok(()), "{url}");
        assert_eq!(app.take_requests(), [open_request(url)], "{url}");
    }
    assert_eq!(URL_SCHEMES, ["https", "http", "mailto", "tel"]);
}

#[test]
fn other_schemes_are_refused() {
    let mut app = app();
    for url in [
        "intent://scan/#Intent;scheme=zxing;end",
        "file:///data/data/app/secret.txt",
        "content://media/external/1",
        "javascript:alert(1)",
        "market://details?id=x",
        "data:text/html,<p>x</p>",
        // No scheme at all: no `:`, or nothing before it.
        "example.org/path",
        "://example.org",
        // A scheme that starts with an allowed one.
        "https2://example.org",
        "tel2:+1",
    ] {
        assert_eq!(
            open(&mut app, url),
            Err(ActionError::SchemeNotAllowed),
            "{url}"
        );
    }
    assert!(app.take_requests().is_empty(), "nothing queued");
}

#[test]
fn a_link_with_a_space_is_refused() {
    let mut app = app();
    for url in [
        "https://example.org/a b",
        " https://example.org",
        "https://example.org/\t",
        "https://example.org/\n",
        "https://example.org/\u{7f}",
        "https://example.org/\0",
        "https://exämple.org",
    ] {
        assert_eq!(open(&mut app, url), Err(ActionError::BadText), "{url:?}");
    }
    assert_eq!(open(&mut app, ""), Err(ActionError::Empty));
    assert!(app.take_requests().is_empty(), "nothing queued");
}

/// A `\` is no character of a link, and parsers read it apart: a browser takes it for `/`, so the
/// host of the first link is `a.b` there and `evil.org` elsewhere. Refused at every place and for
/// every scheme; written `%5C` it is taken.
#[test]
fn a_link_with_a_backslash_is_refused() {
    let mut app = app();
    for url in [
        "https://a.b\\@evil.org/",
        "https:\\\\example.org",
        "https://example.org/a\\b",
        "https://example.org/?q=\\",
        "https://example.org/#\\",
        "mailto:a\\b@example.org",
        "tel:\\1",
    ] {
        assert_eq!(open(&mut app, url), Err(ActionError::BadText), "{url}");
    }
    assert!(app.take_requests().is_empty(), "nothing queued");
    let escaped = "https://example.org/a%5Cb";
    assert_eq!(open(&mut app, escaped), Ok(()));
    assert_eq!(app.take_requests(), [open_request(escaped)]);
}

/// `https://example.org/` and `a`s up to `len` bytes.
fn link_of(len: usize) -> String {
    let mut url = String::from("https://example.org/");
    url.extend(std::iter::repeat_n('a', len - url.len()));
    url
}

#[test]
fn a_link_at_the_limit_is_queued() {
    let mut app = app();
    let url = link_of(MAX_URL_BYTES);
    assert_eq!(url.len(), 8_192);
    assert_eq!(open(&mut app, &url), Ok(()));
    assert_eq!(app.take_requests(), [open_request(&url)]);
}

#[test]
fn a_link_past_the_limit_is_refused() {
    let mut app = app();
    assert_eq!(
        open(&mut app, &link_of(MAX_URL_BYTES + 1)),
        Err(ActionError::TooLong)
    );
    assert!(app.take_requests().is_empty(), "nothing queued");
}

#[test]
fn scheme_case_does_not_matter() {
    let mut app = app();
    for (url, queued) in [
        ("HTTPS://example.org", "https://example.org"),
        ("Http://example.org", "http://example.org"),
        ("MailTo:someone@example.org", "mailto:someone@example.org"),
        ("TEL:+15550100", "tel:+15550100"),
    ] {
        assert_eq!(open(&mut app, url), Ok(()), "{url}");
        assert_eq!(app.take_requests(), [open_request(queued)], "{url}");
    }
    assert_eq!(
        open(&mut app, "JavaScript:alert(1)"),
        Err(ActionError::SchemeNotAllowed)
    );
}

/// The scheme goes to the host in lower case, whatever the app wrote, and the rest as written:
/// a platform may match a scheme by case.
#[test]
fn the_scheme_is_queued_in_lower_case() {
    let mut app = app();
    assert_eq!(open(&mut app, "HTTPS://Example.COM/A?B=C#D"), Ok(()));
    assert_eq!(
        app.take_requests(),
        [open_request("https://Example.COM/A?B=C#D")]
    );
}

#[test]
fn an_http_link_without_a_host_is_refused() {
    let mut app = app();
    for url in [
        "https:",
        "https:example.org",
        "https:/example.org",
        "https://",
        "https:///path",
        "https://?q=1",
        "https://#top",
        "http://user@/",
        "http://:8080/",
        // A bracketed host needs its closing `]` and something inside.
        "https://[",
        "https://[::1",
        "https://[]:8443/",
    ] {
        assert_eq!(open(&mut app, url), Err(ActionError::BadText), "{url}");
    }
    assert!(app.take_requests().is_empty(), "nothing queued");
    // A user part, a port and an IPv6 host still leave a host.
    for url in [
        "https://user@example.org/",
        "https://example.org:8443/",
        "https://[2001:db8::1]:8443/",
    ] {
        assert_eq!(open(&mut app, url), Ok(()), "{url}");
        assert_eq!(app.take_requests(), [open_request(url)], "{url}");
    }
}

#[test]
fn a_second_link_replaces_the_first() {
    let mut app = app();
    assert_eq!(open(&mut app, "https://example.org/first"), Ok(()));
    app.update(clipboard_paste);
    assert_eq!(open(&mut app, "https://example.org/second"), Ok(()));
    assert_eq!(
        app.take_requests(),
        [
            PlatformRequest::Paste,
            open_request("https://example.org/second")
        ],
        "one link waits, the newer, in the order it was asked for"
    );
}

#[test]
fn a_share_queues_its_text() {
    let mut app = app();
    assert_eq!(app.update(|| share_text("a line\nand another")), Ok(()));
    assert_eq!(
        app.take_requests(),
        [PlatformRequest::ShareText {
            text: "a line\nand another".into()
        }]
    );
}

#[test]
fn share_refuses_empty_and_nul_text() {
    let mut app = app();
    assert_eq!(app.update(|| share_text("")), Err(ActionError::Empty));
    assert_eq!(app.update(|| share_text("a\0b")), Err(ActionError::BadText));
    assert!(app.take_requests().is_empty(), "nothing queued");
}

#[test]
fn a_share_is_held_to_its_limit() {
    let mut app = app();
    let at = "é".repeat(MAX_SHARE_TEXT_BYTES / 2);
    assert_eq!(at.len(), 65_536);
    assert_eq!(app.update(|| share_text(&at)), Ok(()));
    let past = format!("{at}a");
    assert_eq!(app.update(|| share_text(&past)), Err(ActionError::TooLong));
    assert_eq!(
        app.take_requests(),
        [PlatformRequest::ShareText { text: at }],
        "the refused share left the earlier one alone"
    );
}

#[test]
fn a_second_share_replaces_the_first() {
    let mut app = app();
    assert_eq!(app.update(|| share_text("first")), Ok(()));
    assert_eq!(app.update(|| share_text("second")), Ok(()));
    assert_eq!(
        app.take_requests(),
        [PlatformRequest::ShareText {
            text: "second".into()
        }]
    );
}

#[test]
fn actions_are_refused_in_the_background() {
    let mut app = app();
    app.set_foreground(false);
    assert_eq!(
        open(&mut app, "https://example.org"),
        Err(ActionError::Background)
    );
    assert_eq!(app.update(|| share_text("x")), Err(ActionError::Background));
    assert_eq!(app.update(open_app_settings), Err(ActionError::Background));
    assert!(app.take_requests().is_empty(), "nothing queued");

    app.set_foreground(true);
    assert_eq!(open(&mut app, "https://example.org"), Ok(()));
    assert_eq!(app.update(|| share_text("x")), Ok(()));
    assert_eq!(app.update(open_app_settings), Ok(()));
    assert_eq!(app.take_requests().len(), 3, "each queued on the return");
}

#[test]
fn a_haptic_in_the_background_is_dropped() {
    let mut app = app();
    app.set_foreground(false);
    app.update(|| haptic(Haptic::Confirm));
    assert!(app.take_requests().is_empty(), "dropped");
    app.set_foreground(true);
    app.update(|| haptic(Haptic::Confirm));
    assert_eq!(
        app.take_requests(),
        [PlatformRequest::Haptic(Haptic::Confirm)]
    );
}

#[test]
fn a_second_haptic_replaces_the_first() {
    let mut app = app();
    app.update(|| {
        haptic(Haptic::Tap);
        haptic(Haptic::Threshold);
    });
    assert_eq!(
        app.take_requests(),
        [PlatformRequest::Haptic(Haptic::Threshold)]
    );
}

/// Going to the background drops the actions still waiting (the host could carry none out
/// there) and keeps every other request.
#[test]
fn going_to_the_background_drops_pending_actions() {
    let mut app = app();
    app.update(|| {
        open_url("https://example.org").expect("a good link");
        clipboard_paste();
        share_text("x").expect("a good text");
        haptic(Haptic::Tap);
        open_app_settings().expect("in the foreground");
    });
    app.set_foreground(false);
    assert_eq!(app.take_requests(), [PlatformRequest::Paste]);
}

#[test]
fn the_settings_request_is_kept_once() {
    let mut app = app();
    assert_eq!(app.update(open_app_settings), Ok(()));
    assert_eq!(app.update(open_app_settings), Ok(()));
    assert_eq!(app.take_requests(), [PlatformRequest::OpenAppSettings]);
}

#[test]
fn each_kind_keeps_its_own_pending_request() {
    let mut app = app();
    app.update(|| {
        open_url("https://example.org").expect("a good link");
        share_text("x").expect("a good text");
        haptic(Haptic::Tap);
        open_app_settings().expect("in the foreground");
    });
    assert_eq!(
        app.take_requests(),
        [
            open_request("https://example.org"),
            PlatformRequest::ShareText { text: "x".into() },
            PlatformRequest::Haptic(Haptic::Tap),
            PlatformRequest::OpenAppSettings,
        ]
    );
}

/// A runtime with no app has no host to take a request: every action is refused there.
#[test]
fn a_runtime_without_an_app_refuses_actions() {
    let rt = Runtime::new();
    rt.enter(|| {
        assert_eq!(
            open_url("https://example.org"),
            Err(ActionError::Background)
        );
        assert_eq!(share_text("x"), Err(ActionError::Background));
        assert_eq!(open_app_settings(), Err(ActionError::Background));
        haptic(Haptic::Tap);
    });
}

#[test]
fn request_debug_prints_lengths_only() {
    let url = open_request("https://example.org/?token=hunter2");
    assert_eq!(format!("{url:?}"), "OpenUrl { len: 34 }");
    let share = PlatformRequest::ShareText {
        text: "hunter2 is the code".into(),
    };
    assert_eq!(format!("{share:?}"), "ShareText { len: 19 }");
    assert_eq!(
        format!("{:?}", PlatformRequest::Haptic(Haptic::LongPress)),
        "Haptic(LongPress)"
    );
    assert_eq!(
        format!("{:?}", PlatformRequest::OpenAppSettings),
        "OpenAppSettings"
    );
}

#[test]
fn each_error_says_a_fixed_sentence() {
    let errors = [
        ActionError::Background,
        ActionError::Empty,
        ActionError::TooLong,
        ActionError::BadText,
        ActionError::SchemeNotAllowed,
    ];
    let sentences: Vec<String> = errors.iter().map(ToString::to_string).collect();
    for (error, sentence) in errors.iter().zip(&sentences) {
        // The crate's style (`PluginError`): lower case, no closing period, no payload.
        assert!(sentence.starts_with("the "), "{error:?}: {sentence}");
        assert!(!sentence.ends_with('.'), "{error:?}: {sentence}");
        let others = sentences.iter().filter(|s| *s == sentence).count();
        assert_eq!(others, 1, "{error:?}'s sentence is its own");
    }
    let error: &dyn std::error::Error = &ActionError::TooLong;
    assert!(error.source().is_none());
}

#[test]
fn every_haptic_kind_is_distinct() {
    let kinds = [
        Haptic::Tap,
        Haptic::LongPress,
        Haptic::Selection,
        Haptic::ToggleOn,
        Haptic::ToggleOff,
        Haptic::Confirm,
        Haptic::Reject,
        Haptic::Threshold,
    ];
    for (i, a) in kinds.iter().enumerate() {
        for b in &kinds[i + 1..] {
            assert_ne!(a, b);
        }
    }
}
