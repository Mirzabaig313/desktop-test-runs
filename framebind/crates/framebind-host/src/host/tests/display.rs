//! What the platform tells the core about how the app is used and shown: the control density,
//! Reduce Transparency and Increase Contrast reach `Env` and want a frame only on a change, and
//! the page colour the platform shows before the first frame.

use super::*;
use framebind_core::{Density, Rgba};
use framebind_widgets::{DEFAULT_LOOK, Look, LookInput, Theme, set_look};

/// The `Env` signals the settings write, kept from the app's root.
#[derive(Clone, Copy)]
struct Seen {
    density: Signal<Density>,
    reduce_transparency: Signal<bool>,
    increase_contrast: Signal<bool>,
}

/// A host whose root keeps the signals of `Env` that the settings write.
fn settings_host() -> (TestHost, Seen) {
    let seen: Rc<Cell<Option<Seen>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let env = cx.env();
            kept.set(Some(Seen {
                density: env.density,
                reduce_transparency: env.reduce_transparency,
                increase_contrast: env.increase_contrast,
            }));
            cx.element()
        }
    });
    let (host, _) = host_with(config);
    (host, seen.get().expect("the root was built"))
}

fn read<T: Clone + 'static>(host: &mut TestHost, signal: Signal<T>) -> T {
    host.core.app.update(|| signal.get_untracked())
}

#[test]
fn control_density_reaches_env_once() {
    let (mut host, seen) = settings_host();
    assert_eq!(read(&mut host, seen.density), Density::Touch, "the start");
    assert!(
        !host.core.control_density(Density::Touch),
        "the start value is no change"
    );
    assert!(host.core.control_density(Density::Compact));
    assert_eq!(read(&mut host, seen.density), Density::Compact);
    assert!(
        !host.core.control_density(Density::Compact),
        "the same density again is no change"
    );
    assert!(host.core.control_density(Density::Touch));
    assert_eq!(read(&mut host, seen.density), Density::Touch);
}

#[test]
fn equal_display_setting_wants_no_frame() {
    let (mut host, seen) = settings_host();
    assert!(!host.core.reduce_transparency(false), "the start value");
    assert!(
        host.core.reduce_transparency(true),
        "a change wants a frame"
    );
    assert!(read(&mut host, seen.reduce_transparency));
    assert!(!host.core.reduce_transparency(true), "the same again");
    assert!(host.core.reduce_transparency(false));
    assert!(!read(&mut host, seen.reduce_transparency));

    assert!(!host.core.increase_contrast(false), "the start value");
    assert!(host.core.increase_contrast(true), "a change wants a frame");
    assert!(read(&mut host, seen.increase_contrast));
    assert!(!host.core.increase_contrast(true), "the same again");
    assert!(host.core.increase_contrast(false));
    assert!(!read(&mut host, seen.increase_contrast));
    assert!(
        !read(&mut host, seen.reduce_transparency),
        "each setting is its own"
    );
}

/// The page colours of this test's `AppConfig::with_page_colors`: unequal channels, so a swapped
/// byte or a swapped theme shows.
fn recorded_page(dark: bool, _density: Density) -> Rgba {
    if dark {
        Rgba(9, 18, 27, 255)
    } else {
        Rgba(201, 202, 203, 255)
    }
}

#[test]
fn page_color_before_a_frame_is_the_apps() {
    let config = gallery().with_page_colors(recorded_page);
    let (host, _) = host_with(config);
    assert_eq!(
        host.core.page_color(false),
        recorded_page(false, Density::Touch)
    );
    assert_eq!(
        host.core.page_color(true),
        recorded_page(true, Density::Touch)
    );
}

#[test]
fn page_color_defaults_to_white_and_black() {
    let (host, _) = host_with(gallery());
    assert_eq!(host.core.page_color(false), Rgba(255, 255, 255, 255));
    assert_eq!(host.core.page_color(true), Rgba(0, 0, 0, 255));
}

#[test]
fn page_color_follows_the_installed_look() {
    let config = gallery().with_page_colors(recorded_page);
    let (mut host, probe, _) = attached_with(config);
    let (_, drawn) = draw(&mut host, &probe, 0);
    assert_eq!(drawn.clear, default_theme(false).colors.background);
    assert_eq!(
        host.core.page_color(false),
        default_theme(false).colors.background,
        "the page that was drawn, not the app's choice for a page before one"
    );
    assert_eq!(
        host.core.page_color(true),
        recorded_page(true, Density::Touch),
        "the other theme has no page drawn, so the app's choice"
    );

    host.core.app.update(|| set_look(DENSITY_LOOK));
    draw(&mut host, &probe, 1);
    let other = density_look_page(false, Density::Touch);
    assert_ne!(
        other,
        default_theme(false).colors.background,
        "the other look's page differs"
    );
    assert_eq!(host.core.page_color(false), other, "the look that was set");
}

/// A look whose page differs between `Touch` and `Compact`, as Glass's does: the colours of the
/// two densities are unequal in both themes.
fn density_page(input: LookInput, mut theme: Theme) -> Theme {
    theme.colors.background = match (input.density, input.dark) {
        (Density::Compact, false) => Rgba(236, 236, 236, 255),
        (Density::Compact, true) => Rgba(30, 30, 30, 255),
        (_, false) => Rgba(242, 242, 247, 255),
        (_, true) => Rgba(0, 0, 0, 255),
    };
    theme
}

const DENSITY_LOOK: Look = DEFAULT_LOOK.with_adjust(density_page);

fn density_look_page(dark: bool, density: Density) -> Rgba {
    DENSITY_LOOK
        .theme(LookInput::new(dark, density, false, false, false))
        .colors
        .background
}

#[test]
fn page_color_before_a_frame_matches_the_first_frame() {
    let config = AppConfig::new(|| {
        framebind_gallery::gallery_with_looks(
            DENSITY_LOOK,
            DENSITY_LOOK,
            framebind_gallery::Layout::Soft,
        )
    })
    .with_page_colors(density_look_page);
    let (mut host, _) = host_with(config);
    assert!(host.core.control_density(Density::Compact));
    let before = host.core.page_color(false);
    assert_eq!(
        before,
        Rgba(236, 236, 236, 255),
        "the Mac's page, not the phone's"
    );
    assert_eq!(host.core.page_color(true), Rgba(30, 30, 30, 255));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    let (_, drawn) = draw(&mut host, &probe, 0);
    assert_eq!(
        drawn.clear, before,
        "the first frame draws the colour the layer showed"
    );
}
