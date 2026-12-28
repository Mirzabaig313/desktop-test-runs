//! The soft keyboard, through the export.

use super::*;

const VIEW: Size = Size { w: 780, h: 1688 };
/// The home indicator's inset.
const HOME_PX: i32 = 68;
const KEYBOARD_PX: f32 = 672.0;

/// A keyboard that covers `px` of a view as high as the screen.
fn cover(host: i64, px: f32) -> bool {
    let bottom = VIEW.h as f32;
    framebind_host_keyboard(host, bottom, bottom, bottom - px, bottom)
}

fn hide(host: i64) -> bool {
    framebind_host_keyboard(host, 0.0, 0.0, 0.0, 0.0)
}

struct Insets {
    host: i64,
    area: Signal<Edges>,
    keyboard: Signal<f32>,
}

impl Insets {
    fn new() -> Self {
        APP_MODE.set(AppMode::SafeArea);
        let (fake, _probe) = FakeBackend::new();
        let (host, _clock) = gallery_host(VIEW.w, VIEW.h, fake);
        APP_MODE.set(AppMode::Declared);
        Self {
            host,
            area: ENV_SAFE_AREA.take().expect("Env::safe_area"),
            keyboard: ENV_KEYBOARD.take().expect("Env::keyboard_inset"),
        }
    }

    /// The safe area's bottom and the keyboard's height, in dp.
    fn bottom_and_keyboard(&self) -> (f32, f32) {
        let (area, keyboard) = (self.area, self.keyboard);
        host_of(self.host)
            .expect("a live host")
            .core_mut()
            .app_mut()
            .update(|| (area.get_untracked().bottom, keyboard.get_untracked()))
    }
}

#[test]
fn the_keyboard_replaces_the_safe_areas_bottom_while_it_is_up() {
    let app = Insets::new();
    assert!(framebind_host_insets(app.host, 0, 0, 0, HOME_PX));
    assert!(cover(app.host, KEYBOARD_PX));
    assert_eq!(app.bottom_and_keyboard(), (336.0, 336.0));
    framebind_host_insets(app.host, 0, 118, 0, HOME_PX);
    assert_eq!(app.bottom_and_keyboard(), (336.0, 336.0), "new bars");
    assert!(hide(app.host));
    assert_eq!(app.bottom_and_keyboard(), (34.0, 0.0));
    framebind_host_destroy(app.host);
}

#[test]
fn a_keyboard_lower_than_the_safe_area_leaves_it() {
    let app = Insets::new();
    assert!(framebind_host_insets(app.host, 0, 0, 0, HOME_PX));
    assert!(cover(app.host, 40.0));
    assert_eq!(app.bottom_and_keyboard(), (34.0, 20.0));
    framebind_host_destroy(app.host);
}

#[test]
fn hostile_keyboard_values_count_as_none() {
    let app = Insets::new();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(cover(app.host, KEYBOARD_PX));
        assert!(framebind_host_keyboard(app.host, bad, bad, bad, bad));
        assert_eq!(app.bottom_and_keyboard(), (0.0, 0.0), "{bad}");
    }
    assert!(framebind_host_keyboard(
        app.host,
        f32::MAX,
        f32::MAX,
        -f32::MAX,
        f32::MAX
    ));
    let cap = 65_536.0 / SCALE;
    assert_eq!(app.bottom_and_keyboard(), (cap, cap), "the inset's cap");
    framebind_host_destroy(app.host);
}

#[test]
fn only_a_change_of_the_keyboard_wants_a_frame() {
    let (host, mut clock) = home_host();
    assert!(!hide(host), "none was up");
    assert!(cover(host, KEYBOARD_PX));
    assert!(frame_due(host));
    settle(host, &mut clock);
    assert!(!cover(host, KEYBOARD_PX));
    assert!(!frame_due(host));
    assert!(hide(host));
    assert!(frame_due(host));
    framebind_host_destroy(host);
}

#[test]
fn a_focused_field_stays_above_the_keyboard() {
    let (host, mut clock) = fields_host();
    framebind_host_insets(host, 0, 118, 0, HOME_PX);
    settle(host, &mut clock);
    let field = |host| middle_px(host, "Password");
    let at = field(host);
    click_at(host, &mut clock, at);
    assert_eq!(focused_label(host).as_deref(), Some("Password"));
    // The keyboard comes, and then grows.
    for top in [at.1 - 60.0, at.1 - 150.0] {
        assert!(field(host).1 > top, "the keyboard would cover it");
        assert!(cover(host, VIEW.h as f32 - top));
        settle(host, &mut clock);
        let y = field(host).1;
        assert!(y > 118.0 && y < top, "{y} with the keyboard at {top}");
    }
    framebind_host_destroy(host);
}
