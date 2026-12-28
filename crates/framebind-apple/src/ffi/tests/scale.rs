//! A change of the display scale converts the insets, as when a window moves to another screen.

use super::*;

fn safe_area_host() -> (i64, Signal<Edges>) {
    APP_MODE.set(AppMode::SafeArea);
    let (fake, _probe) = FakeBackend::new();
    let (host, _clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    let area = ENV_SAFE_AREA.take().expect("the root kept Env::safe_area");
    (host, area)
}

fn safe_area(host: i64, area: Signal<Edges>) -> Edges {
    host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .update(|| area.get_untracked())
}

fn top_only(top: f32) -> Edges {
    Edges {
        start: 0.0,
        top,
        end: 0.0,
        bottom: 0.0,
    }
}

#[test]
fn a_second_config_converts_the_insets_with_the_new_density() {
    let (host, area) = safe_area_host();
    assert!(framebind_host_insets(host, 0, 64, 0, 0));
    assert_eq!(safe_area(host, area), top_only(32.0), "64 px at scale 2");
    // The held 64 px are 16 dp now.
    assert!(framebind_host_config(host, 4.0, 1.0, 0, false));
    assert_eq!(safe_area(host, area), top_only(16.0), "the held insets");
    // The shell sends the next insets at the new scale.
    assert!(framebind_host_insets(host, 0, 128, 0, 0));
    assert_eq!(safe_area(host, area), top_only(32.0), "the next insets");
    framebind_host_destroy(host);
}

#[test]
fn a_config_with_the_same_scale_leaves_the_insets() {
    let (host, area) = safe_area_host();
    assert!(framebind_host_insets(host, 0, 64, 0, 0));
    assert!(
        !framebind_host_config(host, SCALE, 1.0, 0, false),
        "the same scale, font scale and dark setting change nothing"
    );
    assert_eq!(safe_area(host, area), top_only(32.0));
    framebind_host_destroy(host);
}

#[test]
fn a_refused_scale_keeps_the_density_of_the_insets() {
    let (host, area) = safe_area_host();
    assert!(framebind_host_insets(host, 0, 64, 0, 0));
    assert!(!framebind_host_config(host, f32::NAN, 1.0, 0, false));
    assert!(!framebind_host_config(host, 0.0, 1.0, 0, false));
    assert!(framebind_host_insets(host, 0, 128, 0, 0));
    assert_eq!(
        safe_area(host, area),
        top_only(64.0),
        "128 px still at scale 2"
    );
    framebind_host_destroy(host);
}
