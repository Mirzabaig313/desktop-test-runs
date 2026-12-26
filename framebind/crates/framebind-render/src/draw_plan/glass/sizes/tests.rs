use super::*;

fn size(w: u32, h: u32) -> Size {
    Size { w, h }
}

#[test]
fn a_texture_grows_in_steps() {
    assert_eq!(grown(size(1, 129), None), size(128, 256));
    assert_eq!(grown(size(256, 128), None), size(256, 128), "already whole");
    // No smaller than the one it replaces, on either axis.
    let replaced = Some(size(512, 128));
    assert_eq!(grown(size(200, 300), replaced), size(512, 384));
}

#[test]
fn a_device_limit_holds_the_stepped_side() {
    assert!(is_usable(size(4096, 1), 4096));
    // 4,060 px fit the limit, but the texture made for them does not.
    assert!(!is_usable(size(4060, 100), 4064));
    assert!(!is_usable(size(4097, 100), 4096));
    for none in [size(0, 100), size(100, 0)] {
        assert!(!is_usable(none, 4096), "{none:?}");
    }
}

#[test]
fn a_quarter_fills_a_texture() {
    let sheet = size(1024, 1024);
    assert!(is_filled(size(1024, 256), sheet));
    assert!(is_filled(size(1000, 200), sheet), "by its steps");
    assert!(!is_filled(size(1024, 128), sheet));
    assert!(holds(sheet, size(1024, 1024)));
    assert!(!holds(sheet, size(1025, 1)) && !holds(sheet, size(1, 1025)));
}
