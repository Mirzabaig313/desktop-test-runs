//! A link or shared text the host never takes leaves no copy: the outbox keeps one pending
//! request of each host action's kind, and the text of the one a newer request replaces, of
//! one dropped on the move to the background, and of every request still waiting when the app
//! drops (a copy's among them) is wiped before its block is freed. The spy allocator is this binary's global allocator, so it is its own test
//! binary; `watch` counts the blocks freed holding the text.

use framebind_core::reactive::Runtime;
use framebind_core::{BuildCx, PlatformRequest, clipboard_copy, open_url, share_text};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The first text. A `'static` literal: the only heap copy of it is the one the outbox keeps.
const MARKER: &str = "hunter-marker-word";

/// The first link, holding the marker. A `'static` literal, as [`MARKER`].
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

/// The watch sees this path: the same replacement with the wipe skipped frees the marker. A
/// request taken by the host is dropped as a plain `String`, unwiped, so taking the first link
/// and dropping it frees the marker's block.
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

/// The outbox itself wipes what waits in it when it drops, also in a runtime with no app.
#[test]
fn a_copy_pending_in_a_bare_runtime_is_wiped() {
    let rt = Runtime::new();
    rt.enter(|| clipboard_copy(MARKER, false));
    let ((), freed) = watch(MARKER, || drop(rt));
    assert_eq!(freed, 0, "the pending copy was freed unwiped");
}
