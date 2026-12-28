use super::*;

const DRAWS: RendererState = RendererState {
    alive: true,
    away: false,
    secret: false,
    at: Duration::ZERO,
    submitted: 0,
    committed: 0,
};
const SECRET: RendererState = RendererState {
    secret: true,
    ..DRAWS
};
const DEAD: RendererState = RendererState {
    alive: false,
    ..DRAWS
};
const AWAY: RendererState = RendererState { away: true, ..DEAD };

fn later(renderer: RendererState, at: Duration) -> RendererState {
    RendererState { at, ..renderer }
}

/// With a layer, as after the first layout.
fn shown() -> PrivacyCover {
    let mut cover = PrivacyCover::default();
    cover.attaching();
    cover
}

/// Goes to the background, with the masked frame completed or not.
fn leave(cover: &mut PrivacyCover, always: bool, masked: bool) {
    leave_at(cover, always, masked, Duration::ZERO);
}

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
    assert!(cover.on(CoverEvent::Frame, true, DRAWS).up);
    let back = cover.on(CoverEvent::Active, true, DRAWS);
    assert_eq!(back, CoverAnswer::default());
}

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
    assert!(!cover.on(CoverEvent::Frame, true, DEAD).attach);
    assert!(cover.on(CoverEvent::Active, true, DEAD).attach);
    cover.attaching();
    let again = cover.on(CoverEvent::Frame, true, DEAD);
    assert_eq!(again, CoverAnswer::default(), "one try, on an empty page");
    cover.on(CoverEvent::Inactive, true, DEAD);
    assert!(cover.on(CoverEvent::Active, true, DEAD).attach);
}

#[test]
fn a_renderer_that_dies_later_is_replaced() {
    let mut cover = shown();
    leave(&mut cover, true, true);
    come_back(&mut cover);
    assert!(!cover.on(CoverEvent::Active, true, DRAWS).attach);
    assert!(cover.on(CoverEvent::Frame, true, DEAD).attach);
}

/// A scene can be active before its first layout, whose attach is not the one try.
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
fn a_capture_covers_in_every_state() {
    for always in [true, false] {
        let mut cover = shown();
        cover.capture(true, CaptureHiding::App, 0);
        assert!(cover.hears_a_capture());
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

/// The frame was not masked.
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

fn leave_captured(cover: &mut PrivacyCover) {
    cover.on(CoverEvent::Background, false, DRAWS);
    cover.leaving();
}

#[test]
fn a_captured_app_gets_its_renderer_back() {
    let mut cover = shown();
    cover.capture(true, CaptureHiding::App, 0);
    let answer = cover.on(CoverEvent::Frame, true, DEAD);
    assert!(answer.up && answer.attach);
}

/// A capture started from Control Centre, and the scene is active again. 7 frames came before.
fn captured_under_the_cover() -> PrivacyCover {
    let mut cover = shown();
    cover.on(CoverEvent::Inactive, true, DRAWS);
    cover.capture(true, CaptureHiding::Secrets, 7);
    let answer = cover.on(CoverEvent::Active, true, DRAWS);
    assert!(answer.up && !answer.captured, "for the frames alone");
    cover
}

fn up_after(cover: &mut PrivacyCover, now_ns: i64, presented: u64) -> bool {
    cover.frame_asked(now_ns, presented);
    cover.on(CoverEvent::Frame, true, DRAWS).up
}

/// The second masked frame has the drawable of the last unmasked one, so the first one shows.
#[test]
fn a_capture_under_the_cover_waits_for_two_masked_frames() {
    let mut cover = captured_under_the_cover();
    // `u64::MAX` is a renderer that stopped.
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
    // Frames that replaced a waiting one skip numbers.
    let mut cover = captured_under_the_cover();
    assert!(up_after(&mut cover, 5, 12));
    assert!(!up_after(&mut cover, 6, 15));
}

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

/// The rule of two commits holds only for a layer with two drawables.
#[test]
fn the_layer_has_two_drawables() {
    let backend = include_str!("../../../framebind-render/src/metal/backend.rs");
    assert!(backend.contains("const MAX_DRAWABLES: u32 = 2;"));
}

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

fn shows(submitted: u64, committed: u64) -> RendererState {
    RendererState {
        submitted,
        committed,
        ..SECRET
    }
}

fn stopped(submitted: u64, committed: u64) -> RendererState {
    RendererState {
        alive: false,
        ..shows(submitted, committed)
    }
}

#[test]
fn a_renderer_that_stops_as_a_capture_starts_is_covered() {
    for always in [true, false] {
        let mut cover = shown();
        cover.on(CoverEvent::Frame, always, shows(7, 7));
        cover.capture(true, CaptureHiding::Secrets, 7);
        assert!(!cover.on(CoverEvent::Frame, always, shows(8, 7)).up);
        let answer = cover.on(CoverEvent::Frame, always, stopped(8, 7));
        assert!(answer.up && answer.attach && !answer.captured);
        // The second renderer does not start either.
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

/// The masked frame is committed after the page's last event.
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

#[test]
fn a_capture_that_starts_while_away_waits_for_nothing() {
    for always in [true, false] {
        let mut cover = shown();
        cover.on(CoverEvent::Frame, always, SECRET);
        cover.on(CoverEvent::Background, always, SECRET);
        let before = cover.leaving();
        cover.masked(before);
        cover.capture(true, CaptureHiding::Secrets, 7);
        assert!(cover.on(CoverEvent::Frame, always, AWAY).up);
        assert!(!cover.is_masking());
        come_back(&mut cover);
        assert!(!cover.on(CoverEvent::Active, always, DRAWS).up);
    }
}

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

/// The system's picture may be of the frame before the capture.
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

/// The host tells the choice before and after each frame.
#[test]
fn the_same_choice_again_changes_nothing() {
    for hiding in [
        CaptureHiding::Secrets,
        CaptureHiding::App,
        CaptureHiding::Nothing,
    ] {
        let mut cover = captured_under_the_cover();
        assert!(up_after(&mut cover, 5, 8), "one masked frame");
        cover.capture(true, hiding, 8);
        let once = format!("{cover:?}");
        cover.capture(true, hiding, 30);
        assert_eq!(format!("{cover:?}"), once, "{hiding:?}");
    }
}

#[test]
fn a_stricter_choice_under_the_cover_waits_like_a_capture_that_starts() {
    let mut cover = shown();
    cover.on(CoverEvent::Inactive, true, DRAWS);
    cover.capture(true, CaptureHiding::Nothing, 3);
    assert!(!cover.is_masking());
    cover.capture(true, CaptureHiding::Secrets, 7);
    assert!(cover.on(CoverEvent::Active, true, DRAWS).up);
    for (presented, up) in [(7, true), (8, true), (9, false)] {
        assert_eq!(up_after(&mut cover, 5, presented), up, "{presented}");
    }
}

/// The page under the cover is masked since the capture began. The display shows it only after the
/// second frame.
#[test]
fn from_the_app_to_its_secrets_the_cover_waits_for_masked_frames() {
    let mut cover = shown();
    cover.on(CoverEvent::Frame, false, shows(7, 7));
    cover.capture(true, CaptureHiding::App, 7);
    assert!(cover.on(CoverEvent::Frame, false, shows(7, 7)).captured);
    cover.capture(true, CaptureHiding::Secrets, 7);
    for (presented, up) in [(7, true), (8, true), (9, false)] {
        cover.frame_asked(5, presented);
        let answer = cover.on(CoverEvent::Frame, false, shows(9, presented));
        assert_eq!((answer.up, answer.captured), (up, false), "{presented}");
    }
    // Not longer than for a capture that starts.
    cover.capture(true, CaptureHiding::App, 9);
    cover.on(CoverEvent::Frame, false, DRAWS);
    cover.capture(true, CaptureHiding::Secrets, 9);
    assert!(up_after(&mut cover, 5, 9));
    assert!(!up_after(&mut cover, 5 + MAX_MASKING_NS, 9));
}

#[test]
fn a_cover_that_was_not_up_yet_leaves_nothing_to_wait_for() {
    let mut cover = shown();
    cover.on(CoverEvent::Frame, true, DRAWS);
    cover.capture(true, CaptureHiding::App, 7);
    cover.capture(true, CaptureHiding::Secrets, 7);
    assert!(!cover.is_masking());
}

#[test]
fn a_stricter_choice_over_a_stopped_renderer_is_covered() {
    let mut cover = shown();
    cover.on(CoverEvent::Frame, false, shows(7, 7));
    cover.capture(true, CaptureHiding::Nothing, 7);
    assert!(!cover.on(CoverEvent::Frame, false, stopped(7, 7)).up);
    cover.capture(true, CaptureHiding::Secrets, 7);
    assert!(cover.on(CoverEvent::Frame, false, stopped(7, 7)).up);
}

#[test]
fn a_choice_while_away_waits_for_nothing() {
    for (hiding, up) in [
        (CaptureHiding::Secrets, false),
        (CaptureHiding::App, true),
        (CaptureHiding::Nothing, false),
    ] {
        let mut cover = shown();
        cover.capture(true, CaptureHiding::Nothing, 7);
        leave(&mut cover, true, true);
        cover.capture(true, hiding, 7);
        assert!(!cover.is_masking());
        come_back(&mut cover);
        let answer = cover.on(CoverEvent::Active, true, DRAWS);
        assert_eq!((answer.up, answer.captured), (up, up), "{hiding:?}");
    }
}

#[test]
fn only_a_capture_under_the_cover_waits() {
    let mut cover = shown();
    cover.on(CoverEvent::Frame, true, DRAWS);
    cover.capture(true, CaptureHiding::Secrets, 7);
    assert!(!cover.on(CoverEvent::Frame, true, DRAWS).up);
    // Nothing is left to wait for.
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

/// Whether the background is covered when a secret left the page at time 0 with frame 5.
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

/// No frame event came after the secret went.
#[test]
fn a_secret_gone_at_the_move_itself_covers() {
    let mut cover = shown();
    cover.on(CoverEvent::Frame, false, later(SECRET, LINGERS));
    let after = later(DRAWS, 60 * LINGERS);
    cover.on(CoverEvent::Inactive, false, after);
    assert!(cover.on(CoverEvent::Background, false, after).up);
}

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

/// With no return between the two, the layer may still hold the first unmasked frame.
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
