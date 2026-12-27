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

/// The whole app is hidden for a capture: in every state of the scene, for an app that opted out of the
/// other cover too, and off with the capture unless the scene has a reason of its own.
#[test]
fn a_capture_covers_in_every_state() {
    for always in [true, false] {
        let mut cover = shown();
        assert!(cover.capture(true, CaptureHiding::App, 0));
        assert!(!cover.capture(true, CaptureHiding::App, 0), "told before");
        for event in [
            CoverEvent::Frame,
            CoverEvent::Inactive,
            CoverEvent::Background,
            CoverEvent::Active,
        ] {
            let answer = cover.on(event, always, DRAWS);
            assert!(answer.up && answer.captured, "{event:?}");
        }
        cover.capture(false, CaptureHiding::App, 0);
        let answer = cover.on(CoverEvent::Frame, always, DRAWS);
        assert_eq!(answer, CoverAnswer::default());
        cover.capture(true, CaptureHiding::App, 0);
        cover.on(CoverEvent::Inactive, always, DRAWS);
        cover.capture(false, CaptureHiding::App, 0);
        assert_eq!(cover.on(CoverEvent::Frame, always, DRAWS).up, always);
    }
}

/// The capture ends in the background, over a frame that was not masked: the cover stays.
#[test]
fn an_ended_capture_leaves_the_other_reasons() {
    let mut cover = shown();
    cover.capture(true, CaptureHiding::App, 0);
    leave_captured(&mut cover);
    cover.capture(false, CaptureHiding::App, 0);
    assert!(cover.on(CoverEvent::Frame, false, AWAY).up);
    come_back(&mut cover);
    assert!(!cover.on(CoverEvent::Active, false, DRAWS).up);
}

/// To the background with no masked frame.
fn leave_captured(cover: &mut PrivacyCover) {
    cover.on(CoverEvent::Background, false, DRAWS);
    cover.leaving();
}

/// A renderer that stopped is replaced under the cover as without it.
#[test]
fn a_captured_app_gets_its_renderer_back() {
    let mut cover = shown();
    cover.capture(true, CaptureHiding::App, 0);
    let answer = cover.on(CoverEvent::Frame, true, DEAD);
    assert!(answer.up && answer.attach);
}

/// A cover of an active scene over which a capture started from Control Centre, heard of only when the
/// scene is active again; 7 frames were handed over before.
fn captured_under_the_cover() -> PrivacyCover {
    let mut cover = shown();
    cover.on(CoverEvent::Inactive, true, DRAWS);
    cover.capture(true, CaptureHiding::Secrets, 7);
    let answer = cover.on(CoverEvent::Active, true, DRAWS);
    assert!(answer.up && !answer.captured, "for the frames alone");
    cover
}

/// The answer after a frame at `now_ns` with `presented` the newest one committed.
fn up_after(cover: &mut PrivacyCover, now_ns: i64, presented: u64) -> bool {
    cover.frame_asked(now_ns, presented);
    cover.on(CoverEvent::Frame, true, DRAWS).up
}

/// The second masked frame has the drawable of the last unmasked one, which the layer gives back once
/// the first masked one shows in its place.
#[test]
fn a_capture_under_the_cover_waits_for_two_masked_frames() {
    let mut cover = captured_under_the_cover();
    // `u64::MAX` is a renderer that stopped, which commits nothing.
    let steps = [
        (6, true),
        (7, true),
        (8, true),
        (8, true),
        (u64::MAX, true),
        (9, false),
    ];
    for (presented, up) in steps {
        assert_eq!(up_after(&mut cover, 5, presented), up, "{presented}");
    }
    assert!(!cover.is_masking());
    // Frames that replaced one that waited skip numbers: still two commits.
    let mut cover = captured_under_the_cover();
    assert!(up_after(&mut cover, 5, 12));
    assert!(!up_after(&mut cover, 6, 15));
}

/// The capture is heard of before the first layout: a layer that is not there commits nothing.
#[test]
fn a_layer_that_comes_later_is_waited_for() {
    let mut cover = PrivacyCover::default();
    cover.on(CoverEvent::Inactive, true, DRAWS);
    cover.capture(true, CaptureHiding::Secrets, 7);
    cover.on(CoverEvent::Active, true, DRAWS);
    assert!(up_after(&mut cover, 5, u64::MAX));
    cover.attaching();
    assert!(up_after(&mut cover, 6, 8));
    assert!(!up_after(&mut cover, 7, 9));
}

/// Two commits prove that a masked frame shows for a layer of two drawables alone.
#[test]
fn the_layer_has_two_drawables() {
    let backend = include_str!("../../../framebind-render/src/metal/backend.rs");
    assert!(backend.contains("const MAX_DRAWABLES: u32 = 2;"));
}

/// A renderer that is slow holds the cover for a second of frames, and so does a layer that never came.
#[test]
fn a_capture_under_the_cover_locks_nobody_out() {
    let mut no_layer = PrivacyCover::default();
    no_layer.on(CoverEvent::Inactive, true, DRAWS);
    no_layer.capture(true, CaptureHiding::Secrets, 7);
    no_layer.on(CoverEvent::Active, true, DRAWS);
    for (mut cover, presented) in [
        (captured_under_the_cover(), 7),
        (captured_under_the_cover(), 8),
        (no_layer, u64::MAX),
    ] {
        assert_eq!(cover.masking_ends_ns(), None, "no frame was asked for");
        assert!(up_after(&mut cover, 50, presented));
        assert_eq!(cover.masking_ends_ns(), Some(50 + MAX_MASKING_NS));
        assert!(up_after(&mut cover, 49 + MAX_MASKING_NS, presented));
        assert!(!up_after(&mut cover, 50 + MAX_MASKING_NS, presented));
        assert_eq!(cover.masking_ends_ns(), None);
    }
}

/// [`DRAWS`] with a page that shows a secret, `submitted` handed over and `committed` drawn.
fn shows(submitted: u64, committed: u64) -> RendererState {
    RendererState {
        submitted,
        committed,
        ..SECRET
    }
}

/// [`shows`] of a renderer that stopped.
fn stopped(submitted: u64, committed: u64) -> RendererState {
    RendererState {
        alive: false,
        ..shows(submitted, committed)
    }
}

/// The renderer stops before it drew a frame of the capture: the layer keeps the page with the secret, so
/// the cover goes up in front of the user, whatever the app chose for a scene that is not active, and
/// stays until a new renderer drew the page without it.
#[test]
fn a_renderer_that_stops_as_a_capture_starts_is_covered() {
    for always in [true, false] {
        let mut cover = shown();
        cover.on(CoverEvent::Frame, always, shows(7, 7));
        cover.capture(true, CaptureHiding::Secrets, 7);
        assert!(!cover.on(CoverEvent::Frame, always, shows(8, 7)).up);
        let answer = cover.on(CoverEvent::Frame, always, stopped(8, 7));
        assert!(answer.up && answer.attach && !answer.captured);
        // The second renderer does not start, and no time ends the wait.
        cover.attaching();
        for now in [0, 2 * MAX_MASKING_NS] {
            cover.frame_asked(now, u64::MAX);
            assert!(cover.on(CoverEvent::Frame, always, stopped(8, 7)).up);
            assert_eq!(cover.masking_ends_ns(), None);
        }
        for (presented, up) in [(7, true), (9, true), (10, false)] {
            cover.frame_asked(3 * MAX_MASKING_NS, presented);
            let answer = cover.on(CoverEvent::Frame, always, shows(10, presented));
            assert_eq!(answer.up, up, "{presented}");
        }
    }
}

/// None of these has a secret of before the capture on the layer, or none is hidden.
#[test]
fn a_stopped_renderer_is_not_always_covered() {
    let up = |hiding, drew: &[RendererState], stops: RendererState| {
        let mut cover = shown();
        cover.on(CoverEvent::Frame, true, shows(7, 7));
        cover.capture(true, hiding, 7);
        for &renderer in drew {
            cover.on(CoverEvent::Frame, true, renderer);
        }
        cover.on(CoverEvent::Frame, true, stops).up
    };
    assert!(up(CaptureHiding::Secrets, &[], stopped(7, 7)));
    assert!(!up(CaptureHiding::Nothing, &[], stopped(7, 7)));
    assert!(!up(CaptureHiding::Secrets, &[shows(8, 8)], stopped(8, 8)));
    let mut cover = shown();
    cover.on(CoverEvent::Frame, true, DRAWS);
    cover.capture(true, CaptureHiding::Secrets, 7);
    assert!(!cover.on(CoverEvent::Frame, true, DEAD).up, "no secret");
    let mut cover = shown();
    cover.on(CoverEvent::Frame, true, shows(7, 7));
    cover.capture(true, CaptureHiding::Secrets, 7);
    assert!(cover.on(CoverEvent::Frame, true, stopped(7, 7)).up);
    cover.capture(false, CaptureHiding::Secrets, 7);
    assert!(
        !cover.on(CoverEvent::Frame, true, stopped(7, 7)).up,
        "ended"
    );
}

/// The masked frame is committed after the last event of a page that then rests. A renderer that stops later
/// left it on the layer, and nothing is covered; one that stopped before the commit left the page of before.
#[test]
fn a_page_masked_on_the_glass_is_not_covered_later() {
    for (committed, covered) in [(7, true), (8, false)] {
        for secret in [true, false] {
            let mut cover = shown();
            cover.on(CoverEvent::Frame, true, shows(7, 7));
            cover.capture(true, CaptureHiding::Secrets, 7);
            let masked = RendererState {
                secret,
                ..shows(8, 7)
            };
            assert!(!cover.on(CoverEvent::Frame, true, masked).up, "in sight");
            let stops = RendererState {
                secret,
                ..later(stopped(8, committed), 10 * LINGERS)
            };
            let answer = cover.on(CoverEvent::Frame, true, stops);
            assert_eq!(answer.up, covered, "{committed} {secret}");
        }
    }
}

/// A capture that starts in the background of an app that opted out or not: the return's layer is a fresh
/// one with masked frames alone, so nothing is waited for once the scene is active.
#[test]
fn a_capture_that_starts_while_away_waits_for_nothing() {
    for always in [true, false] {
        let mut cover = shown();
        cover.on(CoverEvent::Frame, always, SECRET);
        cover.on(CoverEvent::Background, always, SECRET);
        let before = cover.leaving();
        cover.masked(before);
        assert!(cover.capture(true, CaptureHiding::Secrets, 7));
        assert!(cover.on(CoverEvent::Frame, always, AWAY).up);
        assert!(!cover.is_masking());
        come_back(&mut cover);
        assert!(!cover.on(CoverEvent::Active, always, DRAWS).up);
    }
}

/// The capture ends while the app is away: the reasons of the trip stay, and none of the capture's.
#[test]
fn a_capture_that_ends_while_away_leaves_the_trip_s_reasons() {
    for (hiding, secret) in [
        (CaptureHiding::App, false),
        (CaptureHiding::Secrets, false),
        (CaptureHiding::Secrets, true),
    ] {
        let page = if secret { SECRET } else { DRAWS };
        let mut cover = shown();
        cover.capture(true, hiding, 0);
        cover.on(CoverEvent::Background, false, page);
        let before = cover.leaving();
        cover.masked(before);
        assert_eq!(cover.is_up(false), hiding == CaptureHiding::App || secret);
        cover.capture(false, hiding, 1);
        let answer = cover.on(CoverEvent::Frame, false, AWAY);
        assert_eq!((answer.up, answer.captured), (secret, false), "{hiding:?}");
        come_back(&mut cover);
        assert!(!cover.on(CoverEvent::Active, false, SECRET).up);
    }
}

/// An app that opted out, whose secret became a plain shape a moment before it left: the system's picture
/// may still be of the frame before. One that was hidden longer ago is in no picture.
#[test]
fn a_secret_hidden_by_a_capture_lingers_as_any_other() {
    for (waited, covered) in [(Duration::ZERO, true), (LINGERS, false)] {
        let mut cover = shown();
        cover.on(CoverEvent::Frame, false, shows(7, 7));
        cover.capture(true, CaptureHiding::Secrets, 7);
        let masked = RendererState {
            submitted: 8,
            committed: 8,
            ..DRAWS
        };
        assert!(!cover.on(CoverEvent::Frame, false, masked).up, "in sight");
        let leaves = later(masked, waited);
        assert_eq!(cover.on(CoverEvent::Background, false, leaves).up, covered);
    }
}

#[test]
fn only_a_capture_under_the_cover_waits() {
    // In front of the user nothing flashes.
    let mut cover = shown();
    cover.on(CoverEvent::Frame, true, DRAWS);
    cover.capture(true, CaptureHiding::Secrets, 7);
    assert!(!cover.on(CoverEvent::Frame, true, DRAWS).up);
    // Nothing is left to wait for once it ended, or on the fresh layer of a return.
    let mut cover = captured_under_the_cover();
    cover.capture(false, CaptureHiding::Secrets, 8);
    assert!(!cover.on(CoverEvent::Frame, true, DRAWS).up);
    let mut cover = captured_under_the_cover();
    leave(&mut cover, true, true);
    come_back(&mut cover);
    assert!(!cover.on(CoverEvent::Active, true, DRAWS).up);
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
        captured: true,
    };
    assert_eq!(answer.bits(), COVER_UP | COVER_ATTACH | COVER_CAPTURED);
    assert_eq!(answer.bits().count_ones(), 3, "a bit each");
    assert_eq!(CoverAnswer::default().bits(), 0);
}
