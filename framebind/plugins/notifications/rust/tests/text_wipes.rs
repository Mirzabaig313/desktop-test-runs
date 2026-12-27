//! No way a waiting notification ends frees a block that still holds its text. A binary of its own,
//! since it installs its own allocator.

use framebind_core::plugin::{PluginError, TestNative};
use framebind_plugin_notifications::{
    CHANNEL, Notification, NotificationId, clear, remove, schedule, show,
};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const MARKER: &str = "marker text";
const FIRST: NotificationId = NotificationId::new(0);
const WAITS: NotificationId = NotificationId::new(1);

fn marked() -> Notification {
    Notification::with_user_text(MARKER.to_owned(), Some(MARKER.to_owned()))
}

/// Runs `f` in an app whose half answers nothing, with one show on its way, and returns how many
/// blocks were freed holding the marker, the app's end included.
fn freed_by(f: impl FnOnce()) -> u32 {
    let mut app = TestApp::bare();
    app.install_native(|_| {});
    app.update(|| show(FIRST, Notification::fixed("first"), |_| {}));
    let ((), freed) = watch(MARKER, || {
        app.update(f);
        app.deliver_plugins();
        drop(app);
    });
    freed
}

#[test]
fn a_replaced_waiting_text_is_wiped() {
    let freed = freed_by(|| {
        show(WAITS, marked(), |_| {});
        show(WAITS, Notification::fixed("newer"), |_| {});
    });
    assert_eq!(freed, 0);
}

#[test]
fn a_dropped_waiting_text_is_wiped() {
    let removed = freed_by(|| {
        show(WAITS, marked(), |_| {});
        schedule(WAITS, 1, marked(), |_| {});
        remove(WAITS, |_| {});
    });
    let cleared = freed_by(|| {
        show(WAITS, marked(), |_| {});
        clear(|_| {});
    });
    let behind_a_clear = freed_by(|| {
        clear(|_| {});
        show(WAITS, marked(), |_| {});
        schedule(WAITS, 1, marked(), |_| {});
        schedule(WAITS, 2, marked(), |_| {});
        clear(|_| {});
    });
    assert_eq!(behind_a_clear, 0);
    let ended = freed_by(|| show(WAITS, marked(), |_| {}));
    assert_eq!((removed, cleared, ended), (0, 0, 0));
}

#[test]
fn a_refused_text_is_wiped() {
    let bad = Some(format!("{MARKER}\n"));
    let refused = Notification::with_user_text(MARKER.to_owned(), bad);
    assert_eq!(freed_by(|| show(WAITS, refused, |_| {})), 0);
    let late = marked();
    assert_eq!(freed_by(|| schedule(WAITS, 0, late, |_| {})), 0);
    let ((), unused) = watch(MARKER, || drop(marked().text("fixed")));
    assert_eq!(unused, 0);
}

#[test]
fn a_sent_text_is_wiped() {
    let answer = |native: &TestNative| {
        native.answer(CHANNEL.name(), |_, payload| {
            let marker = MARKER.as_bytes();
            let has_marker = payload.windows(marker.len()).any(|w| w == marker);
            if has_marker {
                Ok(vec![0])
            } else {
                Err(PluginError::BadMessage)
            }
        });
    };
    let mut app = TestApp::bare();
    let native = app.install_native(answer);
    let ((), freed) = watch(MARKER, || {
        app.update(|| {
            show(FIRST, marked(), |outcome| assert_eq!(outcome, Ok(())));
            schedule(WAITS, 1, marked(), |outcome| assert_eq!(outcome, Ok(())));
        });
        app.deliver_plugins();
        drop(native.take());
        drop(app);
    });
    assert_eq!(freed, 0);
}
