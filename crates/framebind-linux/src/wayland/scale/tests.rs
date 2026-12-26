use framebind_host::driver::{Configure, DEFAULT_HEIGHT_DP, DEFAULT_WIDTH_DP, UNSCALED};

use super::{MAX_SCALE_120THS, MIN_SCALE_120THS, ScaleStep, WindowScale, buffer_side};
use crate::wayland::outputs::Outputs;

/// The toplevel's configure of `width` by `height` surface units, shown.
fn logical(width: i32, height: i32) -> Configure {
    Configure {
        width,
        height,
        scale: UNSCALED,
        suspended: false,
    }
}

/// A window scale with a viewport, at a fractional scale of `scale_120ths`.
fn fractional(scale_120ths: u32) -> WindowScale {
    let mut scale = WindowScale::new(true);
    assert!(scale.fractional_scale(scale_120ths));
    scale
}

/// Outputs 1 at scale 1 and 2 at scale 2.
fn two_outputs() -> Outputs {
    let mut outputs = Outputs::default();
    outputs.added(1);
    outputs.added(2);
    outputs.scale_sent(2, 2);
    outputs
}

#[test]
fn a_scale_of_150_in_120ths_sizes_the_buffer() {
    let mut scale = fractional(150);
    let step = scale.configure(logical(1000, 700), &Outputs::default());
    assert_eq!(
        step.configure,
        Configure {
            width: 1250,
            height: 875,
            scale: 1.25,
            suspended: false,
        }
    );
    assert_eq!(step.destination, Some((1000, 700)), "the logical size");
    assert_eq!(step.new_scale, Some(150));
}

#[test]
fn rounding_never_leaves_a_gap() {
    // 1001 * 1.5 = 1501.5: truncated, the buffer is half a pixel short of the surface.
    assert_eq!(buffer_side(1001, 180), 1502);
    // 1001 * 1.25 = 1251.25: rounded up, the buffer is three quarters of a pixel too wide.
    assert_eq!(buffer_side(1001, 150), 1251);
    for scale_120ths in [126, 135, 144, 150, 168, 180, 210, 225, 300] {
        for side in 1..=2_000_i64 {
            let exact = side * i64::from(scale_120ths);
            let px = i64::from(buffer_side(
                i32::try_from(side).expect("small"),
                scale_120ths,
            ));
            // Within half a pixel, and a half rounds away from zero.
            assert!(
                (exact - 59..=exact + 60).contains(&(px * 120)),
                "{side} at {scale_120ths}/120 gave {px}"
            );
        }
    }
}

#[test]
fn a_zero_scale_is_refused() {
    let mut scale = fractional(150);
    assert!(!scale.fractional_scale(0), "zero");
    assert!(
        !scale.fractional_scale(MIN_SCALE_120THS - 1),
        "below the range"
    );
    assert!(!scale.fractional_scale(MAX_SCALE_120THS + 1), "above it");
    assert!(!scale.fractional_scale(u32::MAX), "far above it");
    assert!(!scale.preferred_buffer_scale(0), "an integer zero");
    assert!(!scale.preferred_buffer_scale(-2), "a negative one");
    assert_eq!(
        scale.scale_120ths(&Outputs::default()),
        150,
        "the last good one stays"
    );
    assert!(scale.fractional_scale(MIN_SCALE_120THS), "the range's ends");
    assert!(scale.fractional_scale(MAX_SCALE_120THS));
}

#[test]
fn without_the_protocol_the_integer_scale_applies() {
    let outputs = two_outputs();
    let mut scale = WindowScale::new(true);
    assert!(scale.entered(2, &outputs));
    assert_eq!(scale.scale_120ths(&outputs), 240, "the output's scale");
    assert!(scale.preferred_buffer_scale(3));
    assert_eq!(scale.scale_120ths(&outputs), 360, "the surface's own");
    assert!(scale.fractional_scale(180));
    assert_eq!(
        scale.scale_120ths(&outputs),
        180,
        "the fractional one first"
    );
    let step = scale.configure(logical(800, 600), &outputs);
    assert_eq!((step.configure.width, step.configure.height), (1200, 900));
}

#[test]
fn without_a_viewport_the_window_stays_unscaled() {
    let outputs = two_outputs();
    let mut scale = WindowScale::new(false);
    scale.fractional_scale(150);
    scale.preferred_buffer_scale(2);
    scale.entered(2, &outputs);
    assert_eq!(scale.scale_120ths(&outputs), 120);
    let step = scale.configure(logical(800, 600), &outputs);
    assert_eq!(step.configure, logical(800, 600));
    assert_eq!(step.destination, None, "no viewport to set");
}

#[test]
fn a_move_to_another_output_lays_out_once() {
    let outputs = two_outputs();
    let mut scale = WindowScale::new(true);
    scale.entered(1, &outputs);
    scale.configure(logical(800, 600), &outputs);
    // On both outputs at once, the larger scale applies.
    scale.entered(2, &outputs);
    let step: ScaleStep = scale.rescale(&outputs).expect("the new scale at the enter");
    assert_eq!(step.configure.width, 1600);
    assert_eq!(step.configure.scale, 2.0);
    assert_eq!(step.destination, None, "the logical size is the same");
    scale.left(1);
    assert!(
        scale.rescale(&outputs).is_none(),
        "leaving the old output lays out nothing again"
    );
}

#[test]
fn a_fractional_scale_ignores_the_outputs() {
    let outputs = two_outputs();
    let mut scale = fractional(150);
    scale.entered(1, &outputs);
    scale.configure(logical(800, 600), &outputs);
    scale.entered(2, &outputs);
    assert!(scale.rescale(&outputs).is_none());
    scale.left(1);
    assert!(scale.rescale(&outputs).is_none());
}

#[test]
fn an_unknown_output_is_not_entered() {
    let outputs = two_outputs();
    let mut scale = WindowScale::new(true);
    assert!(!scale.entered(9, &outputs));
    assert!(!scale.left(9));
    assert!(scale.entered(1, &outputs));
    assert_eq!(scale.scale_120ths(&outputs), 120, "only output 1 counts");
}

#[test]
fn a_new_scale_keeps_the_logical_size() {
    let mut scale = fractional(120);
    scale.configure(logical(800, 600), &Outputs::default());
    // The next configure of a floating window often leaves both sides to the app.
    scale.configure(logical(0, 0), &Outputs::default());
    assert!(scale.fractional_scale(240));
    let step = scale.rescale(&Outputs::default()).expect("a new scale");
    assert_eq!((step.configure.width, step.configure.height), (1600, 1200));
    assert!(
        scale.rescale(&Outputs::default()).is_none(),
        "the same scale again"
    );
}

#[test]
fn a_first_size_of_zero_is_the_default() {
    let mut scale = fractional(180);
    let step = scale.configure(logical(0, 0), &Outputs::default());
    assert_eq!(
        step.destination,
        Some((DEFAULT_WIDTH_DP, DEFAULT_HEIGHT_DP))
    );
    assert_eq!(
        (step.configure.width, step.configure.height),
        (DEFAULT_WIDTH_DP * 3 / 2, DEFAULT_HEIGHT_DP * 3 / 2)
    );
}

#[test]
fn an_early_scale_waits_for_the_first_configure() {
    let mut scale = WindowScale::new(true);
    assert!(scale.fractional_scale(150));
    assert!(scale.rescale(&Outputs::default()).is_none(), "no size yet");
    let step = scale.configure(logical(100, 100), &Outputs::default());
    assert_eq!(step.configure.width, 125);
}

#[test]
fn a_refused_size_keeps_the_last_one() {
    let mut scale = fractional(240);
    scale.configure(logical(800, 600), &Outputs::default());
    for (width, height) in [(-5, 600), (800, -1), (10_000, 600), (i32::MAX, 600)] {
        let step = scale.configure(logical(width, height), &Outputs::default());
        assert_eq!(step.destination, None, "{width} by {height}");
        assert_eq!(step.new_scale, None);
        assert!(
            framebind_host::host::viewport::viewport_from_window(
                step.configure.width,
                step.configure.height,
                step.configure.scale
            )
            .is_none(),
            "the driver refuses it too"
        );
    }
    let step = scale.configure(logical(0, 0), &Outputs::default());
    assert_eq!((step.configure.width, step.configure.height), (1600, 1200));
}

#[test]
fn the_destination_is_sent_only_when_it_changes() {
    let mut scale = fractional(150);
    let first = scale.configure(logical(800, 600), &Outputs::default());
    assert_eq!(first.destination, Some((800, 600)));
    let same = scale.configure(logical(800, 600), &Outputs::default());
    assert_eq!(same.destination, None);
    assert_eq!(same.new_scale, None);
    let other = scale.configure(logical(900, 600), &Outputs::default());
    assert_eq!(other.destination, Some((900, 600)));
}

#[test]
fn a_rescale_keeps_the_suspended_state() {
    let mut scale = fractional(120);
    let mut hidden = logical(800, 600);
    hidden.suspended = true;
    scale.configure(hidden, &Outputs::default());
    scale.fractional_scale(180);
    let step = scale.rescale(&Outputs::default()).expect("a new scale");
    assert!(step.configure.suspended);
}

#[test]
fn a_removed_output_is_left() {
    let mut outputs = two_outputs();
    let mut scale = WindowScale::new(true);
    scale.entered(2, &outputs);
    scale.configure(logical(800, 600), &outputs);
    outputs.removed(2);
    assert!(scale.left(2));
    let step = scale.rescale(&outputs).expect("back to scale 1");
    assert_eq!(step.configure.scale, 1.0);
}

#[test]
fn a_tiny_side_never_rounds_to_zero() {
    let mut scale = fractional(30);
    let step = scale.configure(logical(1, 600), &Outputs::default());
    assert_eq!(
        (step.configure.width, step.configure.height),
        (1, 150),
        "1 dp at 0.25 is 1 px, not a side left to the driver"
    );
    assert_eq!(step.destination, Some((1, 600)));
    assert_eq!(buffer_side(1, 59), 1);
    assert_eq!(buffer_side(0, 59), 0, "only a positive side");
}

#[test]
fn the_first_configure_guesses_the_outputs_scale() {
    let mut one = Outputs::default();
    one.added(1);
    one.scale_sent(1, 2);
    let first = WindowScale::new(true).configure(logical(800, 600), &one);
    assert_eq!(first.new_scale, Some(240), "one output at 2");
    let first = WindowScale::new(true).configure(logical(800, 600), &two_outputs());
    assert_eq!(first.new_scale, Some(240), "outputs at 1 and 2");
    let first = WindowScale::new(true).configure(logical(800, 600), &Outputs::default());
    assert_eq!(first.new_scale, Some(120), "no output");
}

#[test]
fn an_enter_ends_the_guess() {
    let outputs = two_outputs();
    let mut scale = WindowScale::new(true);
    scale.configure(logical(800, 600), &outputs);
    assert!(scale.entered(1, &outputs));
    let step = scale.rescale(&outputs).expect("the output it is on");
    assert_eq!(step.new_scale, Some(120));
    scale.left(1);
    assert!(
        scale.rescale(&outputs).is_none(),
        "on no output after an enter is 1, not the guess"
    );
}
