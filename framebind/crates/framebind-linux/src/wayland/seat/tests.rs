//! Which seat the host takes, and the devices in its capabilities.

use super::*;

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
    for (bits, pointer, touch) in [
        (0, false, false),
        (1, true, false),
        (2, false, false),
        (4, false, true),
        (7, true, true),
        (0xFFFF_FFFA, false, false),
    ] {
        assert_eq!(Devices::of(bits), Devices { pointer, touch }, "{bits}");
    }
}
