//! `Secret`: what it shows, and that it wipes itself.

use framebind_test::free_spy::watch;

use crate::Secret;
use crate::platform::Strength;

const MARKER: &str = "marker of a dropped secret";

fn marked() -> Secret {
    Secret::new(MARKER.as_bytes().to_vec().into())
}

#[test]
fn secret_debug_prints_the_length_only() {
    assert_eq!(format!("{:?}", marked()), "Secret { len: 26 }");
    assert_eq!(format!("{:?}", Some(marked())), "Some(Secret { len: 26 })");
}

#[test]
fn a_dropped_secret_is_wiped() {
    let secret = marked();
    let ((), freed) = watch(MARKER, || drop(secret));
    assert_eq!(freed, 0);
    let secret = marked();
    let ((), freed) = watch(MARKER, || drop(secret.into_bytes()));
    assert_eq!(freed, 0, "and the bytes taken out of it");
    let plain = MARKER.as_bytes().to_vec();
    let ((), freed) = watch(MARKER, || drop(plain));
    assert_eq!(freed, 1, "the spy sees a block that is not wiped");
}

#[test]
fn a_moved_secret_leaves_no_tail() {
    // The secret goes to the front of the message's buffer. Then the front is cleared and the block
    // freed as it is, so the spy sees what was left behind it.
    let mut message = vec![b'.'; 40];
    message.extend_from_slice(MARKER.as_bytes());
    let secret = Secret::from_end_of(message.into(), MARKER.len());
    assert_eq!(secret.expose(), MARKER.as_bytes());
    let mut bytes = secret.into_bytes();
    let mut plain = std::mem::take(&mut *bytes);
    plain.fill(0);
    let ((), freed) = watch(MARKER, || drop(plain));
    assert_eq!(freed, 0);
}

#[test]
fn a_strength_keeps_its_two_parts_apart() {
    let shown = |strength: Strength| (strength.needs_app_only(), strength.needs_hardware());
    assert_eq!(shown(Strength::any_strength()), (false, false));
    assert_eq!(shown(Strength::app_only()), (true, false));
    assert_eq!(shown(Strength::any_strength().in_hardware()), (false, true));
    assert_eq!(shown(Strength::app_only().in_hardware()), (true, true));
}
