//! The meter through `framebind-test`: a widget author's test needs none of the helpers the
//! pack's other tests copy.

use framebind_core::{BuildCx, View};
use framebind_test::accesskit::Role;
use framebind_test::{Finder, TestApp};
use framebind_widgets::column;

use crate::strength_meter;

#[test]
fn the_meter_is_found_by_label_and_rests() {
    let mut app =
        TestApp::new(|| move |cx: &mut BuildCx| column((strength_meter(|| 3),)).build(cx));
    let meter = Finder::label("Password strength").and_role(Role::Image);
    assert_eq!(app.value_of(&meter).as_deref(), Some("Good, 3 of 4"));
    app.assert_steady();
}
