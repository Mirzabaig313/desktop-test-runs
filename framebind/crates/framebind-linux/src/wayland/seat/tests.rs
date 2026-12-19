//! Which seat the host takes, the devices in its capabilities, and which window a device's
//! events go to.

use super::*;
use crate::wayland::keyboard::ModifierMasks;

fn seat(name: u32, version: u32) -> ListedGlobal<'static> {
    ListedGlobal {
        name,
        interface: "wl_seat",
        version,
    }
}

#[test]
fn the_first_usable_seat_is_taken() {
    let output = ListedGlobal {
        name: 1,
        interface: "wl_output",
        version: 9,
    };
    let listed = [output, seat(2, 4), seat(3, 7), seat(4, 9)];
    assert_eq!(choose_seat(listed.into_iter()), Some((3, 7)));
    assert_eq!(
        choose_seat([seat(5, 12)].into_iter()),
        Some((5, 9)),
        "at the last version the host reads"
    );
    assert_eq!(choose_seat([output, seat(2, 4)].into_iter()), None);
}

#[test]
fn capabilities_name_the_devices() {
    for (bits, pointer, keyboard, touch) in [
        (0, false, false, false),
        (1, true, false, false),
        (2, false, true, false),
        (4, false, false, true),
        (7, true, true, true),
        (0xFFFF_FFF8, false, false, false),
    ] {
        let devices = Devices {
            pointer,
            keyboard,
            touch,
        };
        assert_eq!(Devices::of(bits), devices, "{bits}");
    }
}

#[test]
fn a_leave_goes_to_the_window_left() {
    let (one, two) = (WindowId::FIRST, WindowId::OTHER);
    let mut focus = WindowFocus::default();
    assert_eq!(focus.leave(), None, "over no window");
    assert_eq!(focus.enter(Some(one)), None);
    assert_eq!(focus.window(), Some(one));
    assert_eq!(focus.enter(Some(one)), None, "still the same window");
    assert_eq!(focus.enter(Some(two)), Some(one), "its leave never came");
    assert_eq!(focus.enter(None), Some(two), "a surface of someone else");
    assert_eq!(focus.window(), None);
    focus.enter(Some(one));
    assert_eq!(focus.leave(), Some(one));
    assert_eq!((focus.window(), focus.leave()), (None, None), "once");
}

#[test]
fn a_key_goes_to_the_focused_window() {
    let (one, two) = (WindowId::FIRST, WindowId::OTHER);
    let key = KeyboardSignal::Key { code: 30, state: 1 };
    let masks = KeyboardSignal::Modifiers(ModifierMasks::default());
    let pace = KeyboardSignal::RepeatInfo {
        rate: 25,
        delay_ms: 600,
    };
    for signal in [key, KeyboardSignal::Enter, KeyboardSignal::Leave] {
        assert_eq!(
            keyboard_window(&signal, Some(two), one),
            Some(two),
            "{signal:?}"
        );
        assert_eq!(
            keyboard_window(&signal, None, one),
            None,
            "{signal:?}: no focus"
        );
    }
    for signal in [masks, pace] {
        assert_eq!(keyboard_window(&signal, None, one), Some(one), "{signal:?}");
        assert_eq!(
            keyboard_window(&signal, Some(two), one),
            Some(one),
            "{signal:?}"
        );
    }
}
