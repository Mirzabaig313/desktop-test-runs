//! The dialog's island motion on the Poco (1268 by 2756 px, density 3.25, 120 Hz): what its
//! frames cost in heap operations, which frames rebuild the accessibility tree under a service,
//! and that nothing is asked for once it has ended. The dialog is S3's (its title, its body and
//! one "Close" action), over a page of text, as `framebind-gallery`'s `dialog_motion` tests pin
//! the platform motion on S3's page; the island is chosen with `Dialog::motion`.
//!
//! A frame's count is pinned by what the frame does, as phases of frames that do the same: the
//! motion's own frames (the shape alone, or the shape and the content's fade) and the frames on
//! which a flag of the island flips (the latch, the fade's end, the handover). The phases'
//! lengths follow the spring and the fade times. Phases of equal counts next to each other read
//! as one run of frames, so the frames are compared one by one. Most frames make no heap
//! operation, so a count does not show that a frame moved anything: `dialog_island.rs` checks
//! what each frame draws (`the_enter_grows_a_pill_into_the_card`,
//! `the_shape_fades_over_a_third_of_travel`, `a_close_fades_the_content_then_shrinks`).

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{Signal, SpringConfig, signal};
use framebind_test::{TestApp, TestAppConfig, heap};

use crate::tests::MAX_FRAMES;
use crate::{DialogMotion, TypeRole, column, dialog, text};

/// One frame at 120 Hz. `TestApp::frame` steps 60 Hz, so the clock here is the test's own.
const FRAME_NS: i64 = 8_333_333;
/// The platform motion's frame (`MOTION_FRAME_OPS` in the gallery's `dialog_motion` tests).
const PLATFORM_FRAME_OPS: u64 = 0;
/// A frame that only moves the shape: the morph written in place and the canvas repainted. The
/// counts here were recorded again on 2026-12-17, when effect reruns stopped allocating (8, 12,
/// 16, 30, 14 and 18 before, in this order, for the enter).
const SHAPE_FRAME_OPS: u64 = 0;
/// A frame in which the content also fades: the card's opacity binding re-runs on the morph.
const CONTENT_FRAME_OPS: u64 = 0;
/// The first frame of the enter, which also puts the dialog's elements on screen.
const ENTER_FIRST_FRAME_OPS: u64 = 15;
/// The frame on which the latch sets: the actions are enabled and the shield lets touches in.
const LATCH_FRAME_OPS: u64 = 2;
/// The frame on which the content's fade ends, in an enter.
const FADE_END_FRAME_OPS: u64 = 0;
/// The last frame of the enter: the scrim and the card take over their own look.
const ENTER_LAST_FRAME_OPS: u64 = 0;
/// The first frame of the exit: the canvas takes over the look again.
const EXIT_FIRST_FRAME_OPS: u64 = 14;
/// The frame on which the content's fade out ends in an exit, and the latch clears.
const LATCH_CLEAR_FRAME_OPS: u64 = 2;
/// The last frame of the exit, which also takes the dialog's elements off the screen.
const EXIT_LAST_FRAME_OPS: u64 = 12;
/// An enter at 120 Hz as phases of (heap operations, frames): the first frame, the shape alone up
/// to the latch, the latch, the fade in, its end, the shape settling, its last frame drawn at
/// the card (the spring settled, `p` exactly 1), and the handover.
const ENTER: [(u64, usize); 7] = [
    (ENTER_FIRST_FRAME_OPS, 1),
    (SHAPE_FRAME_OPS, 46),
    (LATCH_FRAME_OPS, 1),
    (CONTENT_FRAME_OPS, 23),
    (FADE_END_FRAME_OPS, 1),
    (SHAPE_FRAME_OPS, 47),
    (ENTER_LAST_FRAME_OPS, 1),
];
/// An exit at 120 Hz as phases: the first frame, the fade out, its end with the latch cleared,
/// the shrink, and the last frame.
const EXIT: [(u64, usize); 5] = [
    (EXIT_FIRST_FRAME_OPS, 1),
    (CONTENT_FRAME_OPS, 17),
    (LATCH_CLEAR_FRAME_OPS, 1),
    (SHAPE_FRAME_OPS, 49),
    (EXIT_LAST_FRAME_OPS, 1),
];
// A shape-only frame, and a frame of the content's fade, make as many heap operations as the
// platform motion's frame: none.
const _: () = assert!(SHAPE_FRAME_OPS == PLATFORM_FRAME_OPS);
const _: () = assert!(CONTENT_FRAME_OPS == PLATFORM_FRAME_OPS);
/// Time for the warm-up open's announcement to expire (it is kept 1,000 ms), in ms: its expiry
/// is a tree change of its own.
const ANNOUNCEMENT_GONE_MS: u32 = 2_000;

/// One drawn frame: its heap operations, and whether a service rebuilt the tree after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    ops: u64,
    rebuilt: bool,
}

/// A page with S3's dialog in island mode on the Poco's window, and its clock.
struct Page {
    app: TestApp,
    open: Signal<bool>,
    now_ns: i64,
}

impl Page {
    fn new() -> Page {
        Page::with_spring(None)
    }

    /// The page with `spring` set on the dialog when given.
    fn with_spring(spring: Option<SpringConfig>) -> Page {
        let slot = Rc::new(Cell::new(None));
        let in_root = Rc::clone(&slot);
        let app = TestApp::from_config(
            TestAppConfig {
                width_px: 1268,
                height_px: 2756,
                scale: 3.25,
                ..TestAppConfig::default()
            },
            move || {
                let open = signal(false);
                in_root.set(Some(open));
                let fixture = dialog(
                    open,
                    "Fixture dialog",
                    text("A dialog over the sheet and the cards.").style(TypeRole::Body),
                )
                .button("Close", || {})
                .motion(DialogMotion::Island);
                let fixture = match spring {
                    Some(spring) => fixture.island_spring(spring),
                    None => fixture,
                };
                column((text("The page behind the dialog."), fixture)).grow(1.0)
            },
        );
        let now_ns = app.now_ns();
        Page {
            app,
            open: slot.get().expect("built"),
            now_ns,
        }
    }

    /// Opens or closes the dialog and draws 120 Hz frames until none is drawn; each drawn
    /// frame, and the heap operations of the one after them, which draws nothing. With
    /// `service`, each drawn frame is followed by what a host does while an accessibility service
    /// is active: take the change and build the tree. The frames are the app's own, so the
    /// harness's scene stays the one it drew last through [`TestApp::frame`]; the clock is the
    /// later of this page's and the harness's.
    fn play(&mut self, open: bool, service: bool) -> (Vec<Frame>, u64) {
        let signal = self.open;
        self.app.update(|| signal.set(open));
        self.now_ns = self.now_ns.max(self.app.now_ns());
        let mut drawn = Vec::new();
        for _ in 0..MAX_FRAMES {
            self.now_ns += FRAME_NS;
            let (app, now) = (self.app.app_mut(), self.now_ns);
            let ((frame, rebuilt), ops) = heap::count(|| {
                let frame = app.frame(now);
                let rebuilt = service && frame.is_some() && app.take_accessibility_change();
                if rebuilt {
                    drop(app.accessibility_tree());
                }
                (frame, rebuilt)
            });
            let Some(frame) = frame else {
                return (drawn, ops);
            };
            drawn.push(Frame { ops, rebuilt });
            app.recycle_scene(frame.scene);
        }
        panic!("the motion never ends: {drawn:?}");
    }

    /// What a host does after a frame while an accessibility service is active: takes the change
    /// and builds the tree.
    fn serve(&mut self, service: bool) {
        let app = self.app.app_mut();
        if service && app.take_accessibility_change() {
            drop(app.accessibility_tree());
        }
    }

    /// One open and close to build the dialog's text and warm the scene pool, drawn through
    /// [`TestApp::frame`], with `service`. The harness's clock moves with it, and this page's
    /// follows at the next [`Page::play`].
    fn warm_up(&mut self, service: bool) {
        for open in [true, false] {
            let signal = self.open;
            self.app.update(|| signal.set(open));
            for _ in 0..MAX_FRAMES {
                if !self.app.frame() {
                    break;
                }
                self.serve(service);
            }
        }
        self.app.advance_ms(ANNOUNCEMENT_GONE_MS);
        self.app.frame();
        self.serve(service);
    }

    /// Brings the harness's clock to this page's, which the frames of [`Page::play`] moved on
    /// without it, so that a check that draws frames goes forward from the app's last frame.
    fn sync_clock(&mut self) {
        let behind = self.now_ns - self.app.now_ns();
        if behind > 0 {
            self.app.advance_ms(((behind + 999_999) / 1_000_000) as u32);
        }
        let (harness, page) = (self.app.now_ns(), self.now_ns);
        assert!(
            harness >= page,
            "the harness's clock is behind the app's last frame"
        );
    }

    /// [`TestApp::assert_at_rest`] from the app's last frame.
    fn assert_at_rest(&mut self) {
        self.sync_clock();
        self.app.assert_at_rest();
    }

    /// [`TestApp::assert_steady`] from the app's last frame.
    fn assert_steady(&mut self) {
        self.sync_clock();
        self.app.assert_steady();
    }
}

/// The heap operations of `frames`, as runs of equal counts.
fn runs(frames: &[Frame]) -> Vec<(u64, usize)> {
    let mut out: Vec<(u64, usize)> = Vec::new();
    for f in frames {
        match out.last_mut() {
            Some((ops, n)) if *ops == f.ops => *n += 1,
            _ => out.push((f.ops, 1)),
        }
    }
    out
}

/// The heap operations of each frame of `phases`, one entry a frame.
fn frames_of(phases: &[(u64, usize)]) -> Vec<u64> {
    phases
        .iter()
        .flat_map(|&(ops, n)| std::iter::repeat_n(ops, n))
        .collect()
}

/// The heap operations of each of `frames`.
fn ops(frames: &[Frame]) -> Vec<u64> {
    frames.iter().map(|f| f.ops).collect()
}

/// The indices of the frames after which the tree was rebuilt.
fn rebuilt(frames: &[Frame]) -> Vec<usize> {
    (0..frames.len()).filter(|&i| frames[i].rebuilt).collect()
}

#[test]
fn island_frames_make_their_pinned_heap_operations() {
    let mut p = Page::new();
    p.warm_up(false);
    let (open, after_open) = p.play(true, false);
    assert_eq!(ops(&open), frames_of(&ENTER), "{open:?}");
    assert_eq!(
        after_open, 0,
        "no heap operation in the frame after the enter"
    );
    let (close, after_close) = p.play(false, false);
    assert_eq!(ops(&close), frames_of(&EXIT), "{close:?}");
    assert_eq!(
        after_close, 0,
        "no heap operation in the frame after the exit"
    );
}

/// After the warm-up, the open and the close, the page asks for nothing and a repainted frame
/// makes nothing.
fn assert_quiet_after_each_step(mut p: Page) {
    p.warm_up(false);
    p.assert_at_rest();
    p.assert_steady();
    p.play(true, false);
    p.assert_at_rest();
    p.assert_steady();
    p.play(false, false);
    p.assert_at_rest();
    p.assert_steady();
}

#[test]
fn nothing_is_asked_or_allocated_after_the_island() {
    assert_quiet_after_each_step(Page::new());
}

#[test]
fn a_service_rebuilds_the_tree_on_seven_frames() {
    let mut p = Page::new();
    p.app.app_mut().set_accessibility_active(true);
    p.warm_up(true);
    let (open, _) = p.play(true, true);
    // The enter: its first frame (the dialog's nodes), the latch (the actions' `disabled`) and
    // its last (the card's shadow). The exit: its first frame (the overlay hidden, the shadow
    // gone), the latch clearing after the fade out, and its last (the nodes gone).
    let latch = 1 + ENTER[1].1;
    let latch_clear = 1 + EXIT[1].1;
    let enter_last = ENTER.iter().map(|run| run.1).sum::<usize>() - 1;
    assert_eq!(rebuilt(&open), [0, latch, enter_last], "{open:?}");
    // The open's announcement is a timer of 1,000 ms (`ANNOUNCE_KEEP_MS`), counted from the
    // first frame after its hand-over, that asks for no frame before it is due. The enter's last
    // frame is the last one drawn, and the expiry draws nothing but changes the tree: the
    // seventh rebuild. An enter slower than the timer would still run when it expires, and the
    // rebuild would fall inside it.
    assert_eq!(open.len(), enter_last + 1, "no frame after the enter");
    let expiry = p
        .app
        .app()
        .next_deadline_ns()
        .expect("the expiry is pending");
    p.now_ns = expiry - 1;
    let app = p.app.app_mut();
    assert!(app.frame(p.now_ns).is_none(), "no frame before the expiry");
    assert!(!app.take_accessibility_change(), "and no change");
    p.now_ns = expiry;
    let app = p.app.app_mut();
    assert!(app.frame(p.now_ns).is_none(), "the expiry draws nothing");
    assert!(app.take_accessibility_change(), "and changes the tree");
    drop(app.accessibility_tree());
    assert_eq!(app.next_deadline_ns(), None, "nothing is asked after it");
    let (close, _) = p.play(false, true);
    assert_eq!(
        rebuilt(&close),
        [0, latch_clear, close.len() - 1],
        "{close:?}"
    );
    // Every other frame makes what it makes without a service.
    let quiet = |frames: &[Frame]| {
        let kept: Vec<Frame> = frames.iter().copied().filter(|f| !f.rebuilt).collect();
        ops(&kept)
    };
    let enter_quiet = [
        (SHAPE_FRAME_OPS, 46),
        (CONTENT_FRAME_OPS, 23),
        (FADE_END_FRAME_OPS, 1),
        (SHAPE_FRAME_OPS, 47),
    ];
    let exit_quiet = [(CONTENT_FRAME_OPS, 17), (SHAPE_FRAME_OPS, 49)];
    assert_eq!(quiet(&open), frames_of(&enter_quiet), "{open:?}");
    assert_eq!(quiet(&close), frames_of(&exit_quiet), "{close:?}");
}

/// The heap operations of each run of frames, without the runs' lengths.
fn run_ops(frames: &[Frame]) -> Vec<u64> {
    runs(frames).iter().map(|&(ops, _)| ops).collect()
}

/// [`run_ops`] of the frames of `phases`: phases of equal counts next to each other are one run.
fn phase_run_ops(phases: &[(u64, usize)]) -> Vec<u64> {
    let mut out: Vec<u64> = phases.iter().map(|&(ops, _)| ops).collect();
    out.dedup();
    out
}

#[test]
fn a_custom_spring_makes_the_same_frames() {
    // A spring slower than the default keeps the order of the default's runs (the shape alone,
    // the latch, the content's fade, its end, the shape settling): only the lengths differ.
    let mut p = Page::with_spring(Some(SpringConfig::new(25.0, 0.7)));
    p.warm_up(false);
    let (open, after_open) = p.play(true, false);
    let (close, after_close) = p.play(false, false);
    assert_eq!(run_ops(&open), phase_run_ops(&ENTER), "{open:?}");
    assert_eq!(run_ops(&close), phase_run_ops(&EXIT), "{close:?}");
    assert_eq!((after_open, after_close), (0, 0), "nothing after either");
    assert!(
        open.len() > ENTER.iter().map(|r| r.1).sum::<usize>(),
        "a slower enter"
    );
}

#[test]
fn a_custom_spring_asks_for_nothing_at_rest() {
    for spring in [
        SpringConfig::new(25.0, 0.7),
        SpringConfig::new(1_000.0, 0.4),
    ] {
        assert_quiet_after_each_step(Page::with_spring(Some(spring)));
    }
}
