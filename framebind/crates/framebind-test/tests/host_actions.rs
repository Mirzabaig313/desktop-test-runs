//! The text of a link, a share or a copy that the host never takes is wiped, whether a newer
//! request replaces it, the app goes to the background, or the app drops.

use framebind_core::reactive::Runtime;
use framebind_core::{BuildCx, PlatformRequest, clipboard_copy, open_url, share_text};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// A `'static` literal, so the only heap copy is the pending request's.
const MARKER: &str = "hunter-marker-word";

const MARKED_LINK: &str = "https://example.org/?token=hunter-marker-word";

fn app() -> TestApp {
    let mut app = TestApp::new(|| |cx: &mut BuildCx| cx.element());
    drop(app.app_mut().take_requests());
    app
}

#[test]
fn a_replaced_share_text_is_wiped() {
    let mut app = app();
    app.update(|| share_text(MARKER)).expect("a good text");
    let (result, freed) = watch(MARKER, || app.update(|| share_text("another text")));
    result.expect("a good text");
    assert_eq!(freed, 0, "the replaced text was freed unwiped");
    assert_eq!(
        app.app_mut().take_requests(),
        [PlatformRequest::ShareText {
            text: "another text".into()
        }]
    );
}

#[test]
fn a_replaced_link_is_wiped() {
    let mut app = app();
    app.update(|| open_url(MARKED_LINK)).expect("a good link");
    let (result, freed) = watch(MARKER, || {
        app.update(|| open_url("https://example.org/other"))
    });
    result.expect("a good link");
    assert_eq!(freed, 0, "the replaced link was freed unwiped");
    assert_eq!(
        app.app_mut().take_requests(),
        [PlatformRequest::OpenUrl {
            url: "https://example.org/other".into()
        }]
    );
}

/// The control: the host's own request is a plain `String`, and the watch sees it freed.
#[test]
fn a_taken_link_dropped_unwiped_is_seen() {
    let mut app = app();
    app.update(|| open_url(MARKED_LINK)).expect("a good link");
    let ((), freed) = watch(MARKER, || drop(app.app_mut().take_requests()));
    assert_eq!(freed, 1, "the control: an unwiped drop is counted");
}

#[test]
fn a_link_pending_at_the_background_is_wiped() {
    let mut app = app();
    app.update(|| open_url(MARKED_LINK)).expect("a good link");
    let ((), freed) = watch(MARKER, || app.app_mut().set_foreground(false));
    assert_eq!(freed, 0, "the dropped link was freed unwiped");
    assert!(
        app.app_mut().take_requests().is_empty(),
        "the link was dropped"
    );
}

#[test]
fn texts_pending_at_the_app_drop_are_wiped() {
    let mut app = app();
    app.update(|| {
        open_url(MARKED_LINK).expect("a good link");
        clipboard_copy(MARKER, false);
    });
    let ((), freed) = watch(MARKER, || drop(app));
    assert_eq!(freed, 0, "a pending link or copy was freed unwiped");
}

#[test]
fn a_share_pending_at_the_background_is_wiped() {
    let mut app = app();
    app.update(|| share_text(MARKER)).expect("a good text");
    let ((), freed) = watch(MARKER, || app.app_mut().set_foreground(false));
    assert_eq!(freed, 0, "the dropped text was freed unwiped");
    assert!(
        app.app_mut().take_requests().is_empty(),
        "the share was dropped"
    );
}

#[test]
fn a_copy_pending_in_a_bare_runtime_is_wiped() {
    let rt = Runtime::new();
    rt.enter(|| clipboard_copy(MARKER, false));
    let ((), freed) = watch(MARKER, || drop(rt));
    assert_eq!(freed, 0, "the pending copy was freed unwiped");
}
