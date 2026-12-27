use super::*;

/// The renderer states an event can meet.
const DRAWS: RendererState = RendererState {
    alive: true,
    away: false,
    secret: false,
    at: Duration::ZERO,
    submitted: 0,
    committed: 0,
};
/// [`DRAWS`] with a secret on the page.
const SECRET: RendererState = RendererState {
    secret: true,
    ..DRAWS
};
const DEAD: RendererState = RendererState {
    alive: false,
    away: false,
    secret: false,
    at: Duration::ZERO,
    submitted: 0,
    committed: 0,
};
const AWAY: RendererState = RendererState {
    alive: false,
    away: true,
    secret: false,
    at: Duration::ZERO,
    submitted: 0,
    committed: 0,
};

/// `renderer` at the time `at`.
fn later(renderer: RendererState, at: Duration) -> RendererState {
    RendererState { at, ..renderer }
}

/// A cover whose scene has a layer, as after the first layout.
fn shown() -> PrivacyCover {
    let mut cover = PrivacyCover::default();
    cover.attaching();
    cover
}

/// The scene goes to the background: the two events, then the layer goes with its masked frame
/// completed or not.
fn leave(cover: &mut PrivacyCover, always: bool, masked: bool) {
    leave_at(cover, always, masked, Duration::ZERO);
}

/// [`leave`] at the time `at`.
fn leave_at(cover: &mut PrivacyCover, always: bool, masked: bool, at: Duration) {
    let draws = later(DRAWS, at);
    assert_eq!(cover.on(CoverEvent::Inactive, always, draws).up, always);
    let answer = cover.on(CoverEvent::Background, always, draws);
    assert_eq!(answer.up, always, "up before the layer goes");
    let before = cover.leaving();
    assert!(cover.is_up(always), "a panic here leaves it up");
    if masked {
        cover.masked(before);
    }
}

/// The scene comes back: a fresh layer, and an attach to it.
fn come_back(cover: &mut PrivacyCover) {
    cover.returned();
    cover.attaching();
}

#[test]
fn a_new_scene_is_not_covered() {
    let mut cover = shown();
    let answer = cover.on(CoverEvent::Frame, true, DRAWS);
    assert_eq!(answer, CoverAnswer::default());
}

#[test]
fn a_short_trip_covers_until_active() {
    let mut cover = shown();
    assert!(cover.on(CoverEvent::Inactive, true, DRAWS).up);
    // The layer draws on under it.
    assert!(cover.on(CoverEvent::Frame, true, DRAWS).up);
    let back = cover.on(CoverEvent::Active, true, DRAWS);
    assert_eq!(back, CoverAnswer::default());
}

/// The fresh layer holds nothing of before, so the cover goes with the scene's word alone, whether or
/// not a frame was drawn, and not before it.
#[test]
fn a_return_is_covered_until_active() {
    for renderer in [DRAWS, DEAD] {
        let mut cover = shown();
        leave(&mut cover, true, true);
        assert!(cover.on(CoverEvent::Frame, true, AWAY).up);
        come_back(&mut cover);
        assert!(cover.on(CoverEvent::Frame, true, renderer).up);
        assert!(!cover.on(CoverEvent::Active, true, renderer).up);
    }
}

/// The scene is back in the background before it was active: the cover never went.
#[test]
fn a_return_cut_short_stays_covered() {
    let mut cover = shown();
    leave(&mut cover, true, true);
    come_back(&mut cover);
    assert!(cover.on(CoverEvent::Frame, true, DRAWS).up);
    assert!(cover.on(CoverEvent::Background, true, DRAWS).up);
    let before = cover.leaving();
    cover.masked(before);
    assert!(cover.is_up(true));
}

#[test]
fn a_dead_renderer_is_replaced_once_per_activation() {
    let mut cover = shown();
    leave(&mut cover, true, true);
    come_back(&mut cover);
    // It stopped before the scene is active: the attach waits for that.
    assert!(!cover.on(CoverEvent::Frame, true, DEAD).attach);
    assert!(cover.on(CoverEvent::Active, true, DEAD).attach);
    cover.attaching();
    let again = cover.on(CoverEvent::Frame, true, DEAD);
    assert_eq!(again, CoverAnswer::default(), "one try, on an empty page");
    cover.on(CoverEvent::Inactive, true, DEAD);
    assert!(cover.on(CoverEvent::Active, true, DEAD).attach);
}

/// The system refuses the first work of the return, which the renderer finds out only later.
#[test]
fn a_renderer_that_dies_later_is_replaced() {
    let mut cover = shown();
    leave(&mut cover, true, true);
    come_back(&mut cover);
    assert!(!cover.on(CoverEvent::Active, true, DRAWS).attach);
    assert!(cover.on(CoverEvent::Frame, true, DEAD).attach);
}

/// A scene can be active before its first layout: nothing is attached again then, and the layout's
/// attach is not the one try.
#[test]
fn the_first_attach_is_no_second_try() {
    let mut cover = PrivacyCover::default();
    for event in [CoverEvent::Active, CoverEvent::Frame] {
        assert!(!cover.on(event, true, DEAD).attach, "no layout yet");
    }
    cover.attaching();
    assert!(!cover.on(CoverEvent::Frame, true, DRAWS).attach);
    assert!(cover.on(CoverEvent::Frame, true, DEAD).attach);
}

/// The shell was asked and had no size to attach with: the try is still there.
#[test]
fn a_try_counts_once_it_is_made() {
    let mut cover = shown();
    for _ in 0..3 {
        assert!(cover.on(CoverEvent::Frame, true, DEAD).attach);
    }
    cover.attaching();
    assert!(!cover.on(CoverEvent::Frame, true, DEAD).attach);
}

#[test]
fn an_app_that_opted_out_is_not_covered() {
    let mut cover = shown();
    leave(&mut cover, false, true);
    assert!(!cover.is_up(false));
    come_back(&mut cover);
    assert!(!cover.on(CoverEvent::Active, false, DRAWS).up);
}

/// The page shows a secret when the app goes to the background: covered at that event, before the layer
/// goes, whether or not the masked frame was completed, and until the return. While the scene is only
/// inactive the page stays in sight.
#[test]
fn a_secret_covers_despite_the_opt_out() {
    for masked in [true, false] {
        let mut cover = shown();
        assert!(!cover.on(CoverEvent::Inactive, false, SECRET).up);
        assert!(!cover.on(CoverEvent::Frame, false, SECRET).up);
        assert!(cover.on(CoverEvent::Background, false, SECRET).up);
        let before = cover.leaving();
        if masked {
            cover.masked(before);
        }
        cover.drew(false);
        assert!(cover.on(CoverEvent::Frame, false, AWAY).up);
        come_back(&mut cover);
        assert!(!cover.on(CoverEvent::Frame, false, SECRET).up);
        assert!(!cover.on(CoverEvent::Active, false, SECRET).up);
    }
}

/// The frame that took the secret away may not be on the screen yet when the app leaves it.
#[test]
fn a_secret_seen_while_inactive_covers_the_background() {
    for event in [CoverEvent::Inactive, CoverEvent::Frame] {
        let mut cover = shown();
        cover.on(CoverEvent::Inactive, false, DRAWS);
        cover.on(event, false, SECRET);
        assert!(!cover.on(CoverEvent::Frame, false, DRAWS).up, "in sight");
        let after = later(DRAWS, 2 * LINGERS);
        assert!(cover.on(CoverEvent::Background, false, after).up);
    }
}

/// A secret revealed in the very turn the app leaves in: no frame had it before the masked one.
#[test]
fn a_secret_drawn_last_covers_despite_the_opt_out() {
    let mut cover = shown();
    cover.on(CoverEvent::Inactive, false, DRAWS);
    assert!(!cover.on(CoverEvent::Background, false, DRAWS).up);
    let before = cover.leaving();
    cover.masked(before);
    cover.drew(true);
    assert!(cover.is_up(false));
    come_back(&mut cover);
    assert!(!cover.is_up(false));
}

/// A secret that left the page [`LINGERS`] before the scene stopped being active, or one of an earlier
/// trip, says nothing about this one.
#[test]
fn a_secret_of_before_is_forgotten() {
    let mut cover = shown();
    cover.on(CoverEvent::Frame, false, SECRET);
    cover.on(CoverEvent::Frame, false, DRAWS);
    leave_at(&mut cover, false, true, LINGERS);
    cover.drew(true);
    come_back(&mut cover);
    cover.on(CoverEvent::Frame, false, SECRET);
    cover.on(CoverEvent::Active, false, SECRET);
    cover.on(CoverEvent::Frame, false, later(DRAWS, LINGERS));
    leave_at(&mut cover, false, true, 2 * LINGERS);
    cover.drew(false);
    assert!(!cover.is_up(false));
}

/// Whether the background is covered when a secret left the page at time 0 with frame 5, and the scene
/// moves with the renderer as `renderer` says.
fn covers_after_hiding(renderer: RendererState) -> bool {
    let hid = RendererState {
        submitted: 5,
        committed: 4,
        ..DRAWS
    };
    let mut cover = shown();
    cover.on(CoverEvent::Frame, false, SECRET);
    assert!(!cover.on(CoverEvent::Frame, false, hid).up, "in sight");
    cover.on(CoverEvent::Inactive, false, renderer);
    cover.on(CoverEvent::Background, false, renderer).up
}

/// The frame that took a secret away a moment before the scene stopped being active may not be on the
/// glass: too young, not committed, or handed to a renderer that stopped.
#[test]
fn a_secret_lost_a_moment_ago_covers() {
    let moved = |at, committed| RendererState {
        at,
        submitted: 6,
        committed,
        ..DRAWS
    };
    let long_ago = 60 * LINGERS;
    assert!(covers_after_hiding(moved(Duration::ZERO, 5)));
    let just = LINGERS.checked_sub(Duration::from_nanos(1));
    assert!(covers_after_hiding(moved(just.expect("a second"), 5)));
    assert!(!covers_after_hiding(moved(LINGERS, 5)), "replaced since");
    assert!(covers_after_hiding(moved(long_ago, 4)), "not committed");
    let stopped = RendererState {
        alive: false,
        ..moved(long_ago, u64::MAX)
    };
    assert!(covers_after_hiding(stopped));
}

/// No frame event told of the secret's end: the scene's move is the first to see it.
#[test]
fn a_secret_gone_at_the_move_itself_covers() {
    let mut cover = shown();
    cover.on(CoverEvent::Frame, false, later(SECRET, LINGERS));
    let after = later(DRAWS, 60 * LINGERS);
    cover.on(CoverEvent::Inactive, false, after);
    assert!(cover.on(CoverEvent::Background, false, after).up);
}

/// The return's layer is a fresh one, so a secret of before the trip is not on it.
#[test]
fn a_fresh_layer_holds_no_lost_secret() {
    for last in [SECRET, DRAWS] {
        let mut cover = shown();
        cover.on(CoverEvent::Frame, false, SECRET);
        cover.on(CoverEvent::Inactive, false, last);
        assert!(cover.on(CoverEvent::Background, false, last).up);
        let before = cover.leaving();
        cover.masked(before);
        come_back(&mut cover);
        cover.on(CoverEvent::Active, false, DRAWS);
        leave(&mut cover, false, true);
        assert!(!cover.is_up(false));
    }
}

#[test]
fn an_unmasked_frame_covers_despite_the_opt_out() {
    let mut cover = shown();
    leave(&mut cover, false, false);
    assert!(cover.on(CoverEvent::Frame, false, AWAY).up);
    come_back(&mut cover);
    assert!(!cover.on(CoverEvent::Frame, false, DRAWS).up);
}

/// The layer is told twice that it goes, with no return between: an unmasked frame it holds from the
/// first time is not forgotten.
#[test]
fn a_second_leave_forgets_no_unmasked_frame() {
    let mut cover = shown();
    leave(&mut cover, false, false);
    let before = cover.leaving();
    cover.masked(before);
    assert!(cover.is_up(false));
}

#[test]
fn codes_and_bits_are_the_headers() {
    let codes = [
        COVER_EVENT_INACTIVE,
        COVER_EVENT_BACKGROUND,
        COVER_EVENT_ACTIVE,
        COVER_EVENT_FRAME,
    ];
    let events = codes.map(CoverEvent::of);
    let all = [
        CoverEvent::Inactive,
        CoverEvent::Background,
        CoverEvent::Active,
        CoverEvent::Frame,
    ];
    assert_eq!(events, all.map(Some));
    assert_eq!([-1, 4, i32::MAX].map(CoverEvent::of), [None; 3]);
    let answer = CoverAnswer {
        up: true,
        attach: true,
    };
    assert_eq!(answer.bits(), COVER_UP | COVER_ATTACH);
    assert_eq!(CoverAnswer::default().bits(), 0);
}
