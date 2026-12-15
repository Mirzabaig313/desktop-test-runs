//! The soft keyboard's inset the platform sends in physical px: it reaches `Env::keyboard_inset`
//! in dp, wants a frame only on a change, refuses what no screen has, is converted again when
//! the density changes, and leaves the safe area to the insets.

use super::*;
use framebind_core::Edges;

/// The `Env` signals the keyboard's inset and the insets write, kept from the app's root.
#[derive(Clone, Copy)]
struct Seen {
    keyboard: Signal<f32>,
    safe_area: Signal<Edges>,
}

/// A host whose root keeps the signals of `Env` that the inset calls write, at `DENSITY`.
fn keyboard_host() -> (TestHost, Seen) {
    let seen: Rc<Cell<Option<Seen>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let env = cx.env();
            kept.set(Some(Seen {
                keyboard: env.keyboard_inset,
                safe_area: env.safe_area,
            }));
            cx.element()
        }
    });
    let (mut host, _) = host_with(config);
    host.core.config(DENSITY, 1.0, 0, false, |_, _| {});
    (host, seen.get().expect("the root was built"))
}

fn keyboard_dp(host: &mut TestHost, seen: Seen) -> f32 {
    host.core.app.update(|| seen.keyboard.get_untracked())
}

#[test]
fn keyboard_inset_reaches_env_in_dp() {
    let (mut host, seen) = keyboard_host();
    assert_eq!(keyboard_dp(&mut host, seen), 0.0, "the start");
    assert!(host.core.keyboard_inset(825), "a change wants a frame");
    assert!((keyboard_dp(&mut host, seen) - 300.0).abs() < 1e-3);
    assert!(host.core.keyboard_inset(0), "the keyboard went");
    assert_eq!(keyboard_dp(&mut host, seen), 0.0);
}

#[test]
fn equal_keyboard_inset_wants_no_frame() {
    let (mut host, _) = keyboard_host();
    assert!(!host.core.keyboard_inset(0), "the start value");
    assert!(host.core.keyboard_inset(825));
    assert!(!host.core.keyboard_inset(825), "the same again");
}

#[test]
fn negative_keyboard_inset_counts_as_none() {
    let (mut host, seen) = keyboard_host();
    assert!(host.core.keyboard_inset(825));
    assert!(host.core.keyboard_inset(-1), "a negative inset is 0");
    assert_eq!(keyboard_dp(&mut host, seen), 0.0);
    assert!(!host.core.keyboard_inset(i32::MIN), "and is 0 again");
    assert_eq!(keyboard_dp(&mut host, seen), 0.0);
}

#[test]
fn huge_keyboard_inset_is_capped() {
    let (mut host, seen) = keyboard_host();
    assert!(host.core.keyboard_inset(i32::MAX));
    let cap = MAX_INSET_PX as f32 / DENSITY;
    assert!((keyboard_dp(&mut host, seen) - cap).abs() < 1e-2);
    assert!(
        !host.core.keyboard_inset(i32::MAX - 1),
        "every inset past the cap is the cap"
    );
}

#[test]
fn density_change_converts_the_keyboard_again() {
    let (mut host, seen) = keyboard_host();
    assert!(host.core.keyboard_inset(825));
    assert!(host.core.config(2.0 * DENSITY, 1.0, 0, false, |_, _| {}));
    assert!(
        (keyboard_dp(&mut host, seen) - 150.0).abs() < 1e-3,
        "the same px at twice the density"
    );
}

#[test]
fn keyboard_inset_leaves_the_safe_area_alone() {
    let (mut host, seen) = keyboard_host();
    assert!(host.core.insets(0, 132, 0, 825));
    assert!(host.core.keyboard_inset(759));
    let area = host.core.app.update(|| seen.safe_area.get_untracked());
    assert!((area.bottom - 300.0).abs() < 1e-3, "{area:?}");
    assert!(host.core.keyboard_inset(0));
    let after = host.core.app.update(|| seen.safe_area.get_untracked());
    assert_eq!(after, area, "the keyboard's own value leaves the safe area");
}
