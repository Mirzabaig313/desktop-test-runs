//! `Env::hide_in_capture`: the app changes what a capture hides while it runs.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::capture::{AT, PIN, app_of, app_starting, plain_text, sensitive_text};
use super::*;
use crate::CaptureHiding::{self, App as WholeApp, Nothing, Secrets};
use crate::{HostValues, after, effect, wipe_sensitive};

/// An app with a marked text, `hiding` from its start on, after its first frame.
fn app_hiding(hiding: CaptureHiding) -> App {
    let (mut app, _) = app_of(|cx| {
        let e = plain_text(cx, AT);
        cx.mark_secret(e);
        vec![e]
    });
    choose(&mut app, hiding);
    assert_eq!(glyphs(&mut app), Some(PIN.len()));
    app
}

fn choose(app: &mut App, hiding: CaptureHiding) {
    let choice = app.env_for_test().hide_in_capture;
    app.update(|| choice.set(hiding));
}

/// The glyphs of the next frame, or `None` when nothing asks for one.
fn glyphs(app: &mut App) -> Option<usize> {
    let frame = app.frame(0)?;
    Some(testing::instances(&frame.scene).glyphs.len())
}

fn tells_hidden(app: &mut App) -> bool {
    let told = app.env_for_test().secrets_hidden;
    app.update(|| told.get_untracked())
}

#[test]
fn a_stricter_choice_holds_in_the_next_frame() {
    for hiding in [Secrets, WholeApp] {
        let mut app = app_hiding(Nothing);
        app.set_screen_captured(true);
        assert!(!tells_hidden(&mut app));
        app.repaint_all();
        assert_eq!(glyphs(&mut app), Some(PIN.len()), "the app hides nothing");
        choose(&mut app, hiding);
        assert_eq!(app.capture_hiding(), hiding);
        assert!(tells_hidden(&mut app));
        assert_eq!(glyphs(&mut app), Some(0));
        choose(&mut app, hiding);
        assert_eq!(glyphs(&mut app), None, "the same choice again");
    }
}

/// Somebody who sees the screen may be the one who asks the user for it.
#[test]
fn nothing_waits_for_the_end_of_a_capture_that_hides() {
    for hiding in [Secrets, WholeApp] {
        let mut app = app_hiding(hiding);
        app.set_screen_captured(true);
        assert_eq!(glyphs(&mut app), Some(0));
        choose(&mut app, Nothing);
        assert_eq!(app.capture_hiding(), Secrets);
        assert!(tells_hidden(&mut app));
        app.repaint_all();
        assert_eq!(glyphs(&mut app), Some(0), "from {hiding:?}");
        app.set_screen_captured(false);
        assert_eq!(app.capture_hiding(), Nothing);
        assert_eq!(glyphs(&mut app), Some(PIN.len()));
        app.set_screen_captured(true);
        assert_eq!(app.capture_hiding(), Nothing, "it holds in the next one");
        assert!(!tells_hidden(&mut app));
    }
}

#[test]
fn a_stricter_choice_is_not_taken_back_in_the_same_capture() {
    let mut app = app_hiding(Nothing);
    app.set_screen_captured(true);
    choose(&mut app, Secrets);
    choose(&mut app, Nothing);
    assert_eq!(app.capture_hiding(), Secrets);
    assert_eq!(glyphs(&mut app), Some(0));
}

/// Only the host's cover differs, and it follows after a frame.
#[test]
fn a_change_between_the_app_and_its_secrets_asks_for_a_frame() {
    let mut app = app_hiding(Secrets);
    app.set_screen_captured(true);
    assert_eq!(glyphs(&mut app), Some(0));
    for hiding in [WholeApp, Secrets] {
        choose(&mut app, hiding);
        assert_eq!(app.capture_hiding(), hiding);
        assert_eq!(glyphs(&mut app), Some(0));
        assert_eq!(glyphs(&mut app), None);
    }
}

#[test]
fn a_choice_with_no_capture_asks_for_no_frame() {
    let mut app = app_hiding(Secrets);
    for hiding in [Nothing, WholeApp, Nothing, Secrets] {
        choose(&mut app, hiding);
        assert_eq!(app.capture_hiding(), hiding);
        assert!(!tells_hidden(&mut app));
        assert_eq!(glyphs(&mut app), None, "{hiding:?}");
    }
}

#[test]
fn of_two_choices_in_one_call_the_last_counts() {
    for (start, first, last, shown) in [
        (Secrets, Nothing, Secrets, None),
        (Secrets, WholeApp, Nothing, None),
        (Nothing, Secrets, Nothing, None),
        (Nothing, WholeApp, Secrets, Some(0)),
    ] {
        let mut app = app_hiding(start);
        app.set_screen_captured(true);
        app.frame(0);
        let choice = app.env_for_test().hide_in_capture;
        app.update(|| {
            choice.set(first);
            choice.set(last);
        });
        let held = if last == Nothing { start } else { last };
        assert_eq!(app.capture_hiding(), held, "{start:?} {first:?} {last:?}");
        assert_eq!(glyphs(&mut app), shown, "{start:?} {first:?} {last:?}");
    }
}

#[test]
fn a_panic_in_the_same_call_loses_no_choice() {
    let mut app = app_hiding(Nothing);
    app.set_screen_captured(true);
    let env = app.env_for_test();
    let ran = catch_unwind(AssertUnwindSafe(|| {
        app.update(|| {
            env.hide_in_capture.set(Secrets);
            panic!("the app's mistake");
        });
    }));
    assert!(ran.is_err(), "the panic goes on");
    assert_eq!(app.capture_hiding(), Secrets);
    assert_eq!(glyphs(&mut app), Some(0));
}

#[test]
fn a_panic_on_the_news_of_a_choice_shows_no_secret() {
    let mut app = app_hiding(Nothing);
    app.set_screen_captured(true);
    let env = app.env_for_test();
    app.update(move || {
        effect(move || assert!(!env.secrets_hidden.get(), "the app's mistake"));
    });
    let ran = catch_unwind(AssertUnwindSafe(|| choose(&mut app, Secrets)));
    assert!(ran.is_err(), "the panic goes on");
    assert_eq!(glyphs(&mut app), Some(0));
}

#[test]
fn a_timer_s_choice_holds_in_the_frame_it_fires_in() {
    let mut app = app_hiding(Nothing);
    app.set_screen_captured(true);
    app.frame(0);
    let choice = app.env_for_test().hide_in_capture;
    app.update(|| after(0, move || choice.set(Secrets)));
    assert_eq!(glyphs(&mut app), Some(0));
}

/// The frame is laid out by then, and a field could not mask itself any more.
#[test]
fn a_choice_from_a_layout_holds_in_the_next_frame() {
    let (mut app, _) = app_starting(Nothing, |cx| {
        let e = plain_text(cx, AT);
        cx.mark_secret(e);
        let (frame, choice) = (cx.frame_signal(e), cx.env().hide_in_capture);
        effect(move || {
            if frame.get().w > 0.0 {
                choice.set(Secrets);
            }
        });
        vec![e]
    });
    app.set_screen_captured(true);
    let first = app.frame(0).expect("the first frame");
    assert_eq!(app.capture_hiding(), Nothing, "the first shows the secret");
    assert!(first.wants_next, "another one is wanted");
    assert_eq!(glyphs(&mut app), Some(0));
    assert_eq!(app.capture_hiding(), Secrets);
}

#[test]
fn a_choice_and_a_lock_in_one_call_both_hold() {
    let mut app = app_hiding(Nothing);
    app.set_screen_captured(true);
    app.frame(0);
    let choice = app.env_for_test().hide_in_capture;
    app.update(|| {
        wipe_sensitive();
        choice.set(Secrets);
    });
    assert!(app.take_purge_request(), "wiped");
    assert_eq!(glyphs(&mut app), Some(0));
}

/// An effect that locks as soon as something is hidden still wipes in the same call.
#[test]
fn a_lock_on_the_news_of_a_choice_wipes_at_once() {
    let mut app = app_hiding(Nothing);
    app.set_screen_captured(true);
    let env = app.env_for_test();
    app.update(move || {
        effect(move || {
            if env.secrets_hidden.get() {
                wipe_sensitive();
            }
        });
    });
    assert!(!app.take_purge_request());
    choose(&mut app, Secrets);
    assert!(app.take_purge_request());
}

#[test]
fn the_choice_of_before_the_first_frame_holds() {
    // Made while the view is built, from a setting that was read there.
    let (mut app, _) = app_of(|cx| {
        cx.env().hide_in_capture.set(WholeApp);
        vec![sensitive_text(cx, AT)]
    });
    assert_eq!(app.capture_hiding(), WholeApp);
    app.set_screen_captured(true);
    assert_eq!(glyphs(&mut app), Some(0));
    // Made with a capture that runs already.
    let (mut app, _) = app_of(|cx| vec![sensitive_text(cx, AT)]);
    choose(&mut app, Nothing);
    app.set_screen_captured(true);
    choose(&mut app, Secrets);
    assert_eq!(glyphs(&mut app), Some(0));
}

#[test]
fn the_host_values_give_the_start_value() {
    let seen: Rc<Cell<Option<CaptureHiding>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let values = HostValues::new().with_capture_hiding(WholeApp);
    let app = App::with_host_values(painter(), values, move || {
        move |cx: &mut BuildCx| {
            kept.set(Some(cx.env().hide_in_capture.get_untracked()));
            cx.element()
        }
    });
    assert_eq!(seen.get(), Some(WholeApp), "known while the view is built");
    assert_eq!(app.capture_hiding(), WholeApp);
    let app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    assert_eq!(app.capture_hiding(), Secrets);
}

/// The app reads `Env::secrets_hidden` and does not decide it.
#[test]
fn a_write_to_what_is_told_reveals_nothing() {
    let mut app = app_hiding(Secrets);
    app.set_screen_captured(true);
    let told = app.env_for_test().secrets_hidden;
    app.update(|| told.set(false));
    assert!(tells_hidden(&mut app));
    app.repaint_all();
    assert_eq!(glyphs(&mut app), Some(0));
}

/// The caller has the user choose `Nothing`, which waits, and then open the app anew. When the
/// settings are read must not matter.
#[test]
fn opening_the_app_anew_does_not_loosen_a_capture() {
    for start in [Secrets, WholeApp] {
        for in_the_build in [true, false] {
            let (mut app, _) = app_starting(start, move |cx| {
                if in_the_build {
                    cx.env().hide_in_capture.set(Nothing);
                }
                vec![sensitive_text(cx, AT)]
            });
            if !in_the_build {
                choose(&mut app, Nothing);
            }
            app.set_screen_captured(true);
            assert_eq!(app.capture_hiding(), Secrets, "{start:?} {in_the_build}");
            assert!(tells_hidden(&mut app));
            assert_eq!(glyphs(&mut app), Some(0), "{start:?} {in_the_build}");
            app.set_screen_captured(false);
            assert_eq!(glyphs(&mut app), Some(PIN.len()), "it ended");
            app.set_screen_captured(true);
            assert_eq!(app.capture_hiding(), Nothing, "one that starts later");
        }
    }
}

/// No user and no caller can bring about what is compiled in.
#[test]
fn a_start_value_of_nothing_holds_from_the_first_frame() {
    for writes in [&[][..], &[Nothing], &[Secrets, Nothing]] {
        let (mut app, _) = app_starting(Nothing, move |cx| {
            for hiding in writes {
                cx.env().hide_in_capture.set(*hiding);
            }
            vec![sensitive_text(cx, AT)]
        });
        app.set_screen_captured(true);
        assert_eq!(app.capture_hiding(), Nothing, "{writes:?}");
        assert_eq!(glyphs(&mut app), Some(PIN.len()), "{writes:?}");
    }
}

/// iOS said "ended" and "captured" again before the app drew anything.
#[test]
fn an_end_that_no_frame_followed_is_no_end() {
    let mut app = app_hiding(Secrets);
    app.set_screen_captured(true);
    choose(&mut app, Nothing);
    for _ in 0..2 {
        app.set_screen_captured(false);
        app.set_screen_captured(true);
        assert_eq!(app.capture_hiding(), Secrets);
    }
    assert_eq!(glyphs(&mut app), Some(0));
    app.set_screen_captured(false);
    assert_eq!(glyphs(&mut app), Some(PIN.len()));
    app.set_screen_captured(true);
    assert_eq!(app.capture_hiding(), Nothing, "a frame followed that end");
}
