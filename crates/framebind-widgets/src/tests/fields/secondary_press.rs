//! A mouse's right click beside a field: it is a press elsewhere as a tap is, so a shown secret
//! masks again and the field's menu goes, while the focus stays where it is.

use framebind_core::{EditBuffer, PointerButton, PointerEvent, PointerKind, PointerPhase};

use super::{Harness, MS, SCALE, at, click_eye, fill, gap, harness, masked, remasked};
use crate::{column, secret_field, text_field};

impl Harness {
    /// The secondary button goes down at (`x`, `y`) dp, 400 ms after the last event, and stays.
    fn secondary_press(&mut self, x: f32, y: f32) {
        self.now += 400;
        let down = PointerEvent::touch(PointerPhase::Down, 0, x * SCALE, y * SCALE, self.now * MS);
        self.app.pointer(
            down.with_kind(PointerKind::Mouse)
                .with_button(PointerButton::Secondary),
        );
        self.frames(1);
    }
}

#[test]
fn a_right_press_elsewhere_masks_a_shown_secret() {
    let mut h = harness(400.0, EditBuffer::new_secret(), |b| {
        column((secret_field(b), gap(300.0)))
    });
    fill(&mut h, "abc");
    h.tap(100.0, 24.0, 100);
    let field = h.focused();
    let shown = click_eye(&mut h);
    h.secondary_press(100.0, 24.0);
    assert!(!masked(&mut h), "one on the field leaves it shown");
    h.secondary_press(200.0, 200.0);
    assert_eq!(h.focused(), field, "the field keeps the focus");
    remasked(&mut h, shown);
}

#[test]
fn a_right_press_elsewhere_hides_the_menu() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        column((text_field(b), gap(300.0)))
    });
    h.hold(at(TEXT, 8), 24.0, 100);
    h.lift(at(TEXT, 8), 24.0);
    assert_eq!(h.labels().len(), 4);
    h.secondary_press(200.0, 200.0);
    assert_eq!(h.labels(), Vec::<&str>::new(), "the menu hides");
    assert_eq!(h.selection(), 6..11, "the selection stays");
}
