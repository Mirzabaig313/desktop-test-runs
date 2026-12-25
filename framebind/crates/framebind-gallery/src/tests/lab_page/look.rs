//! The gallery's look parameter and the Lab page's look switch. The looks here are two test
//! looks that differ in their fill colour (the second also in its background), so a look that is
//! installed shows in a quad's fill and in the surface's clear colour; the switch's "Soft" button
//! installs the real `SOFT`, which shows in the tonal buttons' fill.

use accesskit::{Action, Role};
use framebind_core::{BackEvent, Density, Rgba};
use framebind_widgets::{ColorRole, Look, LookInput, SOFT, Theme, default_theme};

use super::super::accessibility::{act, is_chosen, one, tree};
use super::super::{H, Phone, SAFE, SCALE, W, app_on, painter, quads, settle_app_with_clear};
use super::{LAB_PAGE, click, frame_label, scroll_to_top};
use crate::build_counts::{Tree, count};
use crate::scene_set::SceneId;
use crate::{Layout, gallery_with_looks, probe};

const START_FILL: Rgba = Rgba(200, 40, 40, 255);
const GLASS_FILL: Rgba = Rgba(30, 90, 220, 255);
const GLASS_BACKGROUND: Rgba = Rgba(10, 60, 40, 255);

fn with_fill(input: LookInput, fill: Rgba) -> Theme {
    let mut themed = default_theme(input.dark);
    themed.colors = themed
        .colors
        .with_role(ColorRole::Primary, fill)
        .with_role(ColorRole::PrimaryFill, fill);
    themed
}

fn start_theme(input: LookInput) -> Theme {
    with_fill(input, START_FILL)
}

fn glass_theme(input: LookInput) -> Theme {
    let mut themed = with_fill(input, GLASS_FILL);
    themed.colors = themed
        .colors
        .with_role(ColorRole::Background, GLASS_BACKGROUND);
    themed
}

const START: Look = Look::new(start_theme);
const GLASS: Look = Look::new(glass_theme);

/// A phone on the gallery that starts with `START` and offers `GLASS` as its "Glass" look.
fn looking_phone() -> Phone {
    let app = app_on(
        || gallery_with_looks(START, GLASS, Layout::Soft),
        painter(),
        W,
        H,
        SAFE,
    );
    let g = probe().expect("App::new builds the gallery");
    Phone {
        app,
        g,
        now: 0,
        scale: SCALE,
    }
}

/// Whether the home screen shows a filled button of `fill`: the "+1" button is one.
fn home_fills(p: &mut Phone, fill: Rgba) -> bool {
    !quads(&p.settle(), fill).is_empty()
}

#[test]
fn gallery_with_looks_installs_the_start_look() {
    let mut p = looking_phone();
    assert!(home_fills(&mut p, START_FILL), "the start look's fill");
    assert!(!home_fills(&mut p, GLASS_FILL));
    assert!(!home_fills(&mut p, default_theme(false).colors.primary));
}

#[test]
fn lab_look_switch_repaints_without_rebuild() {
    let mut p = looking_phone();
    p.open(LAB_PAGE);
    click(&mut p, "Glass");
    assert!(p.app.back(BackEvent::Invoked));
    assert!(home_fills(&mut p, GLASS_FILL), "Home paints the new look");
    assert!(!home_fills(&mut p, START_FILL));
    assert_eq!(count(Tree::Home), 1, "Home is built once");
    assert_eq!(p.depth(), 1, "Back left the Lab page");
}

#[test]
fn lab_look_soft_button_installs_soft() {
    let mut p = looking_phone();
    p.open(LAB_PAGE);
    click(&mut p, "Glass");
    click(&mut p, "Soft");
    assert!(p.app.back(BackEvent::Invoked));
    // The tonal buttons rest on the look's tonal fill, which Soft sets apart from the default
    // look's `surface_pressed`.
    let soft = SOFT.theme(LookInput::new(false, Density::Touch, false, false, false));
    let soft = soft.colors.get(soft.controls.tonal_fill);
    assert_ne!(soft, default_theme(false).colors.surface_pressed);
    assert!(home_fills(&mut p, soft), "Soft's quiet fill");
    assert!(!home_fills(&mut p, GLASS_FILL));
}

#[test]
fn lab_look_segments_mark_the_chosen_one() {
    let mut p = looking_phone();
    p.open(LAB_PAGE);
    let u = tree(&mut p.app);
    assert_eq!(
        [is_chosen(&u, "Glass"), is_chosen(&u, "Soft")],
        [Some(false), Some(true)],
        "the start layout is chosen: a segmented control always has a choice"
    );
    click(&mut p, "Glass");
    let u = tree(&mut p.app);
    assert_eq!(
        [is_chosen(&u, "Glass"), is_chosen(&u, "Soft")],
        [Some(true), Some(false)]
    );
    click(&mut p, "Soft");
    let u = tree(&mut p.app);
    assert_eq!(
        [is_chosen(&u, "Glass"), is_chosen(&u, "Soft")],
        [Some(false), Some(true)]
    );
    // The choice outlives the page: the Lab page opened again shows it.
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    // By its label: with Soft installed the tonal buttons have Soft's fill, which `Phone::open`
    // does not look for.
    click(&mut p, "Lab");
    let u = tree(&mut p.app);
    assert_eq!(is_chosen(&u, "Soft"), Some(true));
}

#[test]
fn lab_look_switch_acts_through_the_tree() {
    let mut p = looking_phone();
    p.open(LAB_PAGE);
    let u = tree(&mut p.app);
    let glass = one(&u, Role::RadioButton, "Glass");
    assert!(act(&mut p.app, glass, Action::Click));
    assert!(p.app.back(BackEvent::Invoked));
    assert!(home_fills(&mut p, GLASS_FILL));
}

/// The colour the surface is cleared to once the app rests: the root box's background.
fn surface_clear(p: &mut Phone) -> Rgba {
    settle_app_with_clear(&mut p.app, &mut p.now).1
}

#[test]
fn lab_look_switch_repaints_the_root_background() {
    let mut p = looking_phone();
    assert_eq!(
        surface_clear(&mut p),
        default_theme(false).colors.background
    );
    p.open(LAB_PAGE);
    click(&mut p, "Glass");
    assert_eq!(surface_clear(&mut p), GLASS_BACKGROUND, "on the Lab page");
    assert!(p.app.back(BackEvent::Invoked));
    assert_eq!(surface_clear(&mut p), GLASS_BACKGROUND, "back on Home");
}

#[test]
fn look_choice_survives_a_frames_back() {
    let mut p = looking_phone();
    p.open(LAB_PAGE);
    click(&mut p, "Glass");
    // A frame replaces the shell; Back builds a new shell that opens the Lab page again.
    click(&mut p, &frame_label(SceneId::SmallChange, 0));
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    // Back lands where the list was (S6's row), so the Look card is above the screen: a row
    // below the fold is not in the tree.
    scroll_to_top(&mut p);
    let u = tree(&mut p.app);
    assert_eq!(is_chosen(&u, "Glass"), Some(true), "the choice is kept");
    assert!(p.app.back(BackEvent::Invoked));
    assert!(home_fills(&mut p, GLASS_FILL), "Home keeps the chosen look");
    assert!(!home_fills(&mut p, START_FILL));
}

#[test]
fn lab_look_control_installs_the_look_and_layout() {
    let mut p = looking_phone();
    p.open(LAB_PAGE);
    // The control always has a choice: the gallery's layout, Soft here.
    let u = tree(&mut p.app);
    assert_eq!(
        [is_chosen(&u, "Glass"), is_chosen(&u, "Soft")],
        [Some(false), Some(true)],
        "the start layout is chosen"
    );
    assert_eq!(p.app.update(|| p.g.navigation.layout.get()), Layout::Soft);

    // Glass installs its look and its layout together, through one control.
    click(&mut p, "Glass");
    let u = tree(&mut p.app);
    assert_eq!(
        [is_chosen(&u, "Glass"), is_chosen(&u, "Soft")],
        [Some(true), Some(false)]
    );
    assert_eq!(p.app.update(|| p.g.navigation.layout.get()), Layout::Glass);
    assert_eq!(
        surface_clear(&mut p),
        GLASS_BACKGROUND,
        "the Glass look is installed"
    );

    // Soft puts both back.
    click(&mut p, "Soft");
    assert_eq!(p.app.update(|| p.g.navigation.layout.get()), Layout::Soft);
    assert_ne!(surface_clear(&mut p), GLASS_BACKGROUND, "Soft's look");
    let u = tree(&mut p.app);
    assert_eq!(is_chosen(&u, "Soft"), Some(true));
}
