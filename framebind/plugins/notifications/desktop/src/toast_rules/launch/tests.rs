use super::*;

fn read(text: &str) -> Option<(u32, u32)> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let (id, place) = read_launch(&units)?;
    Some((id.number(), place.number()))
}

#[test]
fn a_launch_text_holds_two_numbers() {
    for (id, place, text) in [
        (0, 0, "1;0;0"),
        (3, 7, "1;3;7"),
        (23, u32::MAX, "1;23;4294967295"),
    ] {
        let written = launch_text(NotificationId::new(id), Place::new(place));
        assert_eq!(written, text);
        assert_eq!(read(text), Some((id, place)));
        assert!(written.encode_utf16().count() <= MAX_LAUNCH_UNITS);
    }
}

#[test]
fn a_bad_launch_text_tells_nothing() {
    let long = format!("1;3;{}7", "0".repeat(28));
    assert_eq!(long.len(), MAX_LAUNCH_UNITS + 1);
    for text in [
        "",
        ";",
        ";;",
        "1",
        "1;",
        "1;3",
        "1;3;",
        "1;;7",
        ";3;7",
        "3;7",
        // A third number, another version, an id that is none, a place that does not fit.
        "1;3;7;",
        "1;3;7;9",
        "2;3;7",
        "01;3;7",
        "1;24;7",
        "1;4294967299;7",
        "1;3;4294967296",
        // A sign, a space, a zero ahead, another digit, another separator.
        "1;+3;7",
        "1;-3;7",
        "1;3;-7",
        "1; 3;7",
        "1;3 ;7",
        " 1;3;7",
        "1;3;7 ",
        "1;3;7\n",
        "1;03;7",
        "1;3;07",
        "1;٣;7",
        "1;0x3;7",
        "1,3,7",
        "1;3;7\0",
        &long,
    ] {
        assert_eq!(read(text), None, "{text:?}");
    }
}

#[test]
fn a_launch_text_of_33_units_is_not_read() {
    let units = [u16::from(b'0'); MAX_LAUNCH_UNITS + 1];
    assert!(read_launch(&units).is_none());
}

#[test]
fn a_launch_text_that_is_no_utf16_tells_nothing() {
    let mut units: Vec<u16> = "1;3;7".encode_utf16().collect();
    units.push(0xD800);
    assert!(read_launch(&units).is_none());
}
