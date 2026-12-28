//! The app changes what a capture hides while it runs ([`HostCore::capture_hiding`]).

use super::display::glyphs_since;
use super::*;
use crate::CaptureHiding;

const CODE: usize = 4;

/// An app with a marked code that hides nothing, after its first frame, in a capture that runs.
struct Captured {
    host: TestHost,
    probe: Probe,
    choice: Signal<CaptureHiding>,
    seen: u64,
}

fn captured(start: CaptureHiding) -> Captured {
    let kept: Rc<Cell<Option<Signal<CaptureHiding>>>> = Rc::default();
    let keep = Rc::clone(&kept);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            keep.set(Some(cx.env().hide_in_capture));
            let code = framebind_widgets::text("4711").build(cx);
            cx.mark_secret(code);
            code
        }
    });
    let (mut host, probe, _) = attached_with(config.hide_in_capture(start));
    let mut seen = 0;
    host.frame(0);
    assert_eq!(glyphs_since(&host, &probe, &mut seen), [CODE]);
    assert!(host.core.screen_captured(true));
    let choice = kept.get().expect("the root was built");
    Captured {
        host,
        probe,
        choice,
        seen,
    }
}

impl Captured {
    fn choose(&mut self, hiding: CaptureHiding) {
        let choice = self.choice;
        self.host.core.app.update(|| choice.set(hiding));
    }

    fn glyphs(&mut self) -> Vec<usize> {
        glyphs_since(&self.host, &self.probe, &mut self.seen)
    }

    fn due(&self) -> Option<i64> {
        self.host.core.capture_choice_due_ns()
    }
}

/// Runs `call`, whose panic goes on.
fn panics(call: impl FnOnce()) {
    assert!(catch_unwind(AssertUnwindSafe(call)).is_err());
}

fn lose_a_frame(at: &mut Captured, now_ns: i64) {
    at.host.core.app.update(|| {
        framebind_core::after(0, || panic!("the app's mistake"));
    });
    panics(|| {
        at.host.frame(now_ns);
    });
}

#[test]
fn a_choice_changes_what_the_next_frame_hides() {
    use CaptureHiding::{App, Nothing, Secrets};
    for (start, chosen, held, glyphs) in [
        (Nothing, Secrets, Secrets, vec![0]),
        (Nothing, App, App, vec![0]),
        (Secrets, App, App, vec![0]),
        (App, Secrets, Secrets, vec![0]),
        (Secrets, Nothing, Secrets, vec![]),
        (App, Nothing, Secrets, vec![0]),
        (Nothing, Nothing, Nothing, vec![]),
        (Secrets, Secrets, Secrets, vec![]),
    ] {
        let mut at = captured(start);
        at.host.frame(FRAME_NS);
        at.glyphs();
        at.choose(chosen);
        assert_eq!(at.host.core.capture_hiding(), held, "{start:?} {chosen:?}");
        at.host.frame(2 * FRAME_NS);
        assert_eq!(at.glyphs(), glyphs, "{start:?} {chosen:?}");
        assert_eq!(at.due(), None);
    }
}

#[test]
fn a_frame_lost_after_a_stricter_choice_leaves_no_secret() {
    let mut at = captured(CaptureHiding::Nothing);
    lose_a_frame(&mut at, FRAME_NS);
    assert_eq!(at.glyphs(), [], "nothing was to be hidden");
    at.choose(CaptureHiding::Secrets);
    lose_a_frame(&mut at, 2 * FRAME_NS);
    assert_eq!(at.glyphs(), [0], "an empty page");
    lose_a_frame(&mut at, 3 * FRAME_NS);
    assert_eq!(at.glyphs(), [], "once");
}

/// The choice and the panic are in the same timer, in the frame itself.
#[test]
fn a_choice_in_a_lost_frame_leaves_no_secret() {
    let mut at = captured(CaptureHiding::Nothing);
    let choice = at.choice;
    at.host.core.app.update(|| {
        framebind_core::after(0, move || {
            choice.set(CaptureHiding::Secrets);
            panic!("the app's mistake");
        });
    });
    panics(|| {
        at.host.frame(FRAME_NS);
    });
    assert_eq!(at.glyphs(), [0], "an empty page");
    at.host.core.app.repaint_all();
    at.host.frame(2 * FRAME_NS);
    assert_eq!(at.glyphs(), [0], "the app's page");
    assert_eq!(at.host.core.last_unmasked_frame(), 1);
    lose_a_frame(&mut at, 3 * FRAME_NS);
    assert_eq!(at.glyphs(), [], "the masked page stays");
}

/// Chooses when a frame that holds a secret was handed over already.
struct ChoosesAfterTheFrame(Signal<CaptureHiding>);

impl AccessibilitySync for ChoosesAfterTheFrame {
    fn sync(&mut self, app: &mut App, _scale: f32, _frame_ns: Option<i64>) {
        app.update(|| self.0.set(CaptureHiding::Secrets));
    }

    fn update(&mut self, _app: &mut App, _scale: f32) {}

    fn trees_built(&self) -> u32 {
        0
    }

    fn deadline_ns(&self, _app: &App) -> Option<i64> {
        None
    }

    fn forget_tree(&mut self) {}
}

#[test]
fn a_choice_behind_a_frame_knows_what_that_frame_shows() {
    let mut at = captured(CaptureHiding::Nothing);
    at.host.core.app.repaint_all();
    let mut chooses = ChoosesAfterTheFrame(at.choice);
    at.host.core.frame(FRAME_NS, &mut chooses);
    assert_eq!(at.glyphs(), [CODE]);
    assert_eq!(at.host.core.last_unmasked_frame(), 2);
    assert_eq!(at.due(), Some(FRAME_NS), "that frame did not follow it");
    lose_a_frame(&mut at, 2 * FRAME_NS);
    assert_eq!(at.glyphs(), [0], "an empty page");
}

/// The call that panicked tells nobody that a frame is wanted.
#[test]
fn a_choice_makes_a_frame_due() {
    let mut at = captured(CaptureHiding::Nothing);
    at.host.frame(FRAME_NS);
    assert_eq!(at.due(), None);
    let choice = at.choice;
    panics(|| {
        at.host.core.app.update(|| {
            choice.set(CaptureHiding::Secrets);
            panic!("the app's mistake");
        });
    });
    assert_eq!(at.due(), Some(FRAME_NS));
    assert_eq!(at.host.next_deadline_ns(), Some(FRAME_NS));
    lose_a_frame(&mut at, 2 * FRAME_NS);
    assert_eq!(at.due(), None, "a frame was tried, whatever came of it");
}

/// Only the shell's cover can follow then, and it asks after a frame.
#[test]
fn a_choice_makes_a_frame_due_with_nothing_that_draws() {
    let mut at = captured(CaptureHiding::Nothing);
    at.host.frame(FRAME_NS);
    at.host.detach();
    assert_eq!(at.host.next_deadline_ns(), None);
    at.choose(CaptureHiding::Secrets);
    assert_eq!(at.host.next_deadline_ns(), Some(FRAME_NS));
    at.host.frame(2 * FRAME_NS);
    assert_eq!(at.host.next_deadline_ns(), None);
    assert!(at.host.core.screen_captured(false));
    at.host.frame(3 * FRAME_NS);
    at.choose(CaptureHiding::Nothing);
    assert_eq!(at.host.next_deadline_ns(), None, "none without a capture");
    at.choose(CaptureHiding::Secrets);
    assert!(at.host.core.screen_captured(true));
    at.host.foreground(false);
    at.choose(CaptureHiding::App);
    assert_eq!(at.host.next_deadline_ns(), None, "none while away");
}

/// Each start of the app and each new scene has a host of its own, whose root reads the user's
/// stored choice before the shell reports the capture.
#[test]
fn a_new_host_does_not_loosen_a_capture() {
    for (start, stored, glyphs) in [
        (CaptureHiding::App, CaptureHiding::Nothing, 0),
        (CaptureHiding::Secrets, CaptureHiding::Nothing, 0),
        (CaptureHiding::Nothing, CaptureHiding::Nothing, CODE),
        (CaptureHiding::Nothing, CaptureHiding::Secrets, 0),
    ] {
        for _ in 0..2 {
            let config = AppConfig::new(move || {
                move |cx: &mut BuildCx| {
                    cx.env().hide_in_capture.set(stored);
                    let code = framebind_widgets::text("4711").build(cx);
                    cx.mark_secret(code);
                    code
                }
            });
            let (mut host, probe, _) = attached_with(config.hide_in_capture(start));
            assert!(host.core.screen_captured(true));
            host.frame(0);
            let first = glyphs_since(&host, &probe, &mut 0);
            assert_eq!(first, [glyphs], "{start:?} {stored:?}");
        }
    }
}
