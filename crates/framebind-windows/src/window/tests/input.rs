//! The decoding of the window's input messages: where a pointer's samples come from, a pointer
//! that is gone, the wheel's setting, and what is no input.

use std::cell::Cell;

use framebind_core::Modifiers;
use framebind_host::host::viewport::Viewport;

use super::super::input::*;
use crate::messages::ScreenPoint;
use crate::messages::pointer::{
    PointerStep, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERLEAVE, WM_POINTERUPDATE,
};

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ctrl: false,
    alt: false,
    meta: false,
};

/// Windows' answers: pointer 1 is a pen with three samples, at (110, 220), (120, 230) and
/// (130, 240) on the screen; the client area's corner is at (100, 200).
struct Reads {
    history: Cell<Option<bool>>,
    /// Whether the mouse sends pointer messages.
    mouse_is_pointer: bool,
    /// Whether Windows gives the client area's place.
    placed: bool,
    /// The flags each pointer record carries.
    flags: u32,
}

impl InputReads for Reads {
    fn pointer_readings(&self, id: u16, history: bool, into: &mut Readings) {
        self.history.set(Some(history));
        if id != 1 {
            return;
        }
        let count = if history { 3 } else { 1 };
        for step in (3 - count)..3 {
            into.push(PointerReading {
                pointer_type: 3,
                flags: self.flags,
                input_data: 240,
                at: ScreenPoint {
                    x_px: 110 + step * 10,
                    y_px: 220 + step * 10,
                },
                time_ns: if step == 2 {
                    0
                } else {
                    1_000 + i64::from(step)
                },
            });
        }
    }

    fn client_origin(&self) -> Option<ScreenPoint> {
        self.placed.then_some(ScreenPoint {
            x_px: 100,
            y_px: 200,
        })
    }

    fn mouse_is_pointer(&self) -> bool {
        self.mouse_is_pointer
    }

    fn message_position(&self) -> ScreenPoint {
        ScreenPoint {
            x_px: 150,
            y_px: 260,
        }
    }

    fn modifiers(&self) -> Modifiers {
        SHIFT
    }

    fn base_character(&self, virtual_key: u16) -> Option<char> {
        (virtual_key == 0x41).then_some('a')
    }

    fn wheel_units(&self, horizontal: bool) -> u32 {
        if horizontal { 2 } else { 3 }
    }
}

fn reads() -> Reads {
    Reads {
        history: Cell::new(None),
        mouse_is_pointer: true,
        placed: true,
        flags: 0x0002,
    }
}

/// The scroll a wheel message makes at a scale of 1: where it is in the client area and how far
/// it moves.
fn scrolled(input: Option<InputMessage>) -> (f32, f32, f32) {
    let Some(InputMessage::Wheel {
        wheel,
        mut settings,
        origin,
    }) = input
    else {
        panic!("not a wheel: {input:?}");
    };
    settings.scale = 1.0;
    let scroll = wheel.scroll(settings, origin, 1).expect("a scroll");
    (scroll.x_px, scroll.y_px, scroll.dy_px)
}

const TOLD: Option<Viewport> = Some(Viewport {
    width_px: 800,
    height_px: 600,
    scale: 1.5,
});
const NOW: i64 = 5_000;

/// A pointer message's `wparam`: the id, and the flags in range.
fn pointer_of(id: u16) -> usize {
    usize::from(id) | 0x0002 << 16
}

fn samples(input: Option<InputMessage>) -> (PointerStep, Vec<(i32, f32, f32, i64)>) {
    let Some(InputMessage::Pointer { message, samples }) = input else {
        panic!("not a pointer: {input:?}");
    };
    let seen = samples.as_slice().iter();
    let seen = seen
        .map(|s| (s.pointer_type, s.x_px, s.y_px, s.time_ns))
        .collect();
    (message.step, seen)
}

#[test]
fn a_hover_has_its_history_in_client_pixels() {
    let reads = reads();
    // The message's own position is ignored: any process can post one.
    let lparam = 0x7FFF_7FFF;
    let input = decode((WM_POINTERUPDATE, pointer_of(1), lparam), &reads, TOLD, NOW);
    let (step, seen) = samples(input);
    assert_eq!(step, PointerStep::Hover);
    assert_eq!(
        seen,
        [
            (3, 10.0, 20.0, 1_000),
            (3, 20.0, 30.0, 1_001),
            (3, 30.0, 40.0, NOW)
        ],
        "oldest first, and a sample with no time takes the message's"
    );
    assert_eq!(reads.history.get(), Some(true));
}

#[test]
fn a_press_reads_its_own_sample() {
    let reads = reads();
    let down = 1 | (0x0002 | 0x0004 | 0x0010) << 16;
    let (_, seen) = samples(decode((WM_POINTERDOWN, down, 0), &reads, TOLD, NOW));
    assert_eq!(seen.len(), 1);
    assert_eq!(reads.history.get(), Some(false));
}

#[test]
fn a_pointer_windows_refuses_goes_to_windows() {
    let input = decode((WM_POINTERUPDATE, pointer_of(9), 0), &reads(), TOLD, NOW);
    assert!(input.is_none());
}

#[test]
fn a_gone_pointer_still_leaves_and_loses_its_capture() {
    for msg in [WM_POINTERLEAVE, WM_POINTERCAPTURECHANGED] {
        let input = decode((msg, pointer_of(9), 0), &reads(), TOLD, NOW);
        let (_, seen) = samples(input);
        assert_eq!(seen, [(0, 0.0, 0.0, NOW)], "{msg:#x}");
    }
}

#[test]
fn no_pointer_or_wheel_before_the_first_size() {
    const WM_MOUSEWHEEL: u32 = 0x020A;
    for msg in [WM_POINTERUPDATE, WM_MOUSEWHEEL] {
        assert!(decode((msg, pointer_of(1), 0), &reads(), None, NOW).is_none());
    }
}

#[test]
fn a_wheel_takes_the_setting_of_its_direction() {
    let old_mouse = Reads {
        mouse_is_pointer: false,
        ..reads()
    };
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const WM_MOUSEHWHEEL: u32 = 0x020E;
    for (msg, units, page_px) in [(WM_MOUSEWHEEL, 3, 600.0), (WM_MOUSEHWHEEL, 2, 800.0)] {
        let input = decode((msg, 120 << 16, 0), &old_mouse, TOLD, NOW);
        let Some(InputMessage::Wheel {
            settings, origin, ..
        }) = input
        else {
            panic!("not a wheel: {input:?}");
        };
        assert_eq!(
            (settings.units, settings.page_px, settings.scale),
            (units, page_px, 1.5)
        );
        assert_eq!(Some(origin), reads().client_origin());
    }
}

#[test]
fn a_key_has_its_modifiers_and_base_character() {
    let input = decode((0x0100, 0x41, 1), &reads(), None, NOW);
    let Some(InputMessage::Key { mods, base, .. }) = input else {
        panic!("not a key: {input:?}");
    };
    assert_eq!((mods, base), (SHIFT, Some('a')));
}

#[test]
fn every_character_message_is_one() {
    for msg in [0x0102, 0x0103, 0x0106, 0x0107] {
        let input = decode((msg, 0x61, 1), &reads(), None, NOW);
        assert!(
            matches!(input, Some(InputMessage::Character { .. })),
            "{msg:#x}"
        );
    }
}

#[test]
fn another_message_is_no_input() {
    const WM_SIZE: u32 = 0x0005;
    assert!(decode((WM_SIZE, 0, 0), &reads(), TOLD, NOW).is_none());
}

#[test]
fn the_newest_samples_are_kept() {
    let mut kept = Samples::new();
    for step in 0..40 {
        kept.push(crate::messages::pointer::PointerInput {
            time_ns: step,
            ..Default::default()
        });
    }
    let times: Vec<i64> = kept.as_slice().iter().map(|s| s.time_ns).collect();
    let newest: Vec<i64> = (24..40).collect();
    assert_eq!(times, newest);
}

#[test]
fn a_pointer_wheel_reads_its_delta_and_place_from_windows() {
    const WM_POINTERWHEEL: u32 = 0x024E;
    // The message says a notch back at the screen's corner; Windows' record says two notches
    // forward at (130, 240).
    let wparam = 1 | usize::from((-120_i16).cast_unsigned()) << 16;
    let input = decode((WM_POINTERWHEEL, wparam, 0), &reads(), TOLD, NOW);
    // Three lines of 16 dp a notch, two notches.
    assert_eq!(scrolled(input), (30.0, 40.0, 96.0));
}

#[test]
fn a_pointer_wheel_windows_refuses_is_dropped() {
    const WM_POINTERHWHEEL: u32 = 0x024F;
    assert!(decode((WM_POINTERHWHEEL, pointer_of(9), 0), &reads(), TOLD, NOW).is_none());
}

#[test]
fn an_old_wheel_counts_only_while_the_mouse_is_no_pointer() {
    const WM_MOUSEWHEEL: u32 = 0x020A;
    // The message's own place, which any process can post, is (1000, 1000).
    let message = (WM_MOUSEWHEEL, 120 << 16, 1000 | 1000 << 16);
    assert!(
        decode(message, &reads(), TOLD, NOW).is_none(),
        "pointer wheels come"
    );
    let old_mouse = Reads {
        mouse_is_pointer: false,
        ..reads()
    };
    // Where Windows kept the cursor for the message: (150, 260), so (50, 60) in the client.
    assert_eq!(
        scrolled(decode(message, &old_mouse, TOLD, NOW)),
        (50.0, 60.0, 48.0)
    );
}

#[test]
fn the_flags_come_from_windows_not_the_message() {
    // The message says the first button is down; Windows' record says the second, in contact.
    let reads = Reads {
        flags: 0x0002 | 0x0004 | 0x0020,
        ..reads()
    };
    let wparam = 1 | (0x0002 | 0x0004 | 0x0010) << 16;
    let input = decode((WM_POINTERDOWN, wparam, 0), &reads, TOLD, NOW);
    let Some(InputMessage::Pointer { message, .. }) = input else {
        panic!("not a pointer: {input:?}");
    };
    assert!(!message.first_button);
    assert!(!message.other_buttons.is_empty());
}

#[test]
fn no_place_for_the_client_area_drops_the_input() {
    const WM_POINTERWHEEL: u32 = 0x024E;
    let unplaced = Reads {
        placed: false,
        ..reads()
    };
    for msg in [WM_POINTERUPDATE, WM_POINTERWHEEL] {
        assert!(
            decode((msg, pointer_of(1), 0), &unplaced, TOLD, NOW).is_none(),
            "{msg:#x}"
        );
    }
}
