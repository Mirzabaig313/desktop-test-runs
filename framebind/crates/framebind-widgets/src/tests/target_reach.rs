//! Buttons, icon buttons and text fields draw at the look's `control_height` and are tapped
//! over the look's `min_target`, through the core hit outset (Apple draws a 34.5 pt button in a
//! 44 pt tap area; Soft draws 44 dp in 48 dp).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Role, Toggled};
use framebind_core::{BuildCx, Density, EditBuffer, ElementId, Signal, View, signal, testing};
use framebind_test::{Finder, TestApp, TestAppConfig};

use super::accessibility::{all, tree};
use super::premul;
use crate::{
    ButtonVariant, Controls, DEFAULT_LOOK, Look, LookInput, Theme, button, column, icon_button,
    icons, secret_field, set_look, text_field,
};

pub(super) const SCALE: f32 = 2.0;
/// Room above and below the control, so a tap over its outset lands on the column and not on
/// the window's edge.
pub(super) const MARGIN: f32 = 20.0;

/// Glass's controls: 44 dp targets with 34.5 dp controls at `Touch`, 24 dp with 24 dp at
/// `Compact` (the values of the iPhone and Mac tables).
fn glass_like(input: LookInput, base: Theme) -> Theme {
    let controls = if input.density == Density::Compact {
        Controls::new(24.0, 24.0, 28.0, 0.5, 0.5, 3.0, 0.0)
    } else {
        Controls::new(44.0, 34.5, 44.0, 0.0, 0.5, 3.0, 0.0)
    };
    base.with_controls(controls)
}

pub(super) const GLASS_LIKE: Look = DEFAULT_LOOK.with_adjust(glass_like);

/// A look and a density with the target and the height its controls have, and the reach
/// of the outset the wiring gives them: half of the difference, at least 0.
pub(super) struct Case {
    pub(super) name: &'static str,
    pub(super) look: Look,
    pub(super) density: Density,
    pub(super) target: f32,
    pub(super) height: f32,
}

impl Case {
    pub(super) fn reach(&self) -> f32 {
        ((self.target - self.height) / 2.0).max(0.0)
    }
}

pub(super) const CASES: [Case; 4] = [
    Case {
        name: "Soft Touch",
        look: DEFAULT_LOOK,
        density: Density::Touch,
        target: 48.0,
        height: 44.0,
    },
    Case {
        name: "Soft Compact",
        look: DEFAULT_LOOK,
        density: Density::Compact,
        target: 24.0,
        height: 32.0,
    },
    Case {
        name: "Glass Touch",
        look: GLASS_LIKE,
        density: Density::Touch,
        target: 44.0,
        height: 34.5,
    },
    Case {
        name: "Glass Compact",
        look: GLASS_LIKE,
        density: Density::Compact,
        target: 24.0,
        height: 24.0,
    },
];

#[derive(Clone, Copy, Debug)]
enum Kind {
    Button,
    Icon,
    Field,
}

const KINDS: [Kind; 3] = [Kind::Button, Kind::Icon, Kind::Field];

/// The focus and the buffer the fixture's root made.
type Built = (Signal<Option<ElementId>>, Signal<EditBuffer>);

/// One control in a column with `MARGIN` around it, in `case`'s look, and what its taps did.
struct Fixture {
    app: TestApp,
    taps: Rc<Cell<u32>>,
    focus: Signal<Option<ElementId>>,
    buffer: Signal<EditBuffer>,
    find: Finder,
}

pub(super) fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 1600,
        scale: SCALE,
        ..TestAppConfig::default()
    }
}

fn fixture(case: &Case, kind: Kind) -> Fixture {
    let taps = Rc::new(Cell::new(0));
    let state: Rc<RefCell<Option<Built>>> = Rc::default();
    let (counted, keep) = (Rc::clone(&taps), Rc::clone(&state));
    let mut app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let buffer = signal(EditBuffer::new("hello"));
            *keep.borrow_mut() = Some((cx.env().focus, buffer));
            let tapped = Rc::clone(&counted);
            let on_tap = move || tapped.set(tapped.get() + 1);
            let content = match kind {
                Kind::Button => column((button("Go").on_tap(on_tap),)),
                Kind::Icon => column((icon_button(icons::PLUS, "Add")
                    .variant(ButtonVariant::Filled)
                    .on_tap(on_tap),)),
                Kind::Field => column((text_field(buffer),)),
            };
            content.padding_xy(MARGIN, MARGIN).build(cx)
        }
    });
    app.update(|| set_look(case.look));
    app.app_mut().set_density(case.density);
    app.settle();
    let (focus, buffer) = state.borrow().expect("built");
    let find = Finder::role(match kind {
        Kind::Field => Role::TextInput,
        _ => Role::Button,
    });
    Fixture {
        app,
        taps,
        focus,
        buffer,
        find,
    }
}

impl Fixture {
    /// The control's drawn box in dp: x0, y0, x1, y1.
    fn bounds(&mut self) -> [f32; 4] {
        let b = self.app.node(&self.find).bounds_dp;
        [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32]
    }

    /// Whether a tap at (`x`, `y`) pressed the button or focused the field.
    fn acts_on_tap_at(&mut self, x: f32, y: f32) -> bool {
        let focus = self.focus;
        self.app.update(|| focus.set(None));
        let before = self.taps.get();
        self.app.tap_at(x, y);
        let focused = self.app.update(|| focus.get().is_some());
        self.taps.get() > before || focused
    }
}

/// The height in dp of the first quad drawn in `fill`, by the scene.
fn drawn_height(app: &TestApp, fill: [f32; 4]) -> f32 {
    let scene = testing::instances(app.scene());
    let quad = scene
        .quads
        .iter()
        .find(|q| q.fill == fill)
        .expect("the control's container");
    quad.bounds[3] / SCALE
}

#[test]
fn a_control_draws_at_the_looks_control_height() {
    for case in &CASES {
        for kind in KINDS {
            let mut f = fixture(case, kind);
            let colors = case.look.theme(input(case)).colors;
            let fill = match kind {
                Kind::Field => colors.surface,
                _ => colors.primary_fill,
            };
            assert_eq!(
                drawn_height(&f.app, premul(fill)),
                case.height,
                "{}, {kind:?}: the drawn quad",
                case.name
            );
            let [_, y0, _, y1] = f.bounds();
            assert_eq!(
                y1 - y0,
                case.height,
                "{}, {kind:?}: the accessibility bounds are the drawn box",
                case.name
            );
        }
    }
}

fn input(case: &Case) -> LookInput {
    LookInput::new(false, case.density, false, false, false)
}

#[test]
fn a_tap_in_the_outset_acts_and_a_tap_past_the_target_misses() {
    for case in &CASES {
        for kind in KINDS {
            let mut f = fixture(case, kind);
            let [x0, y0, x1, y1] = f.bounds();
            let (x, reach) = ((x0 + x1) / 2.0, case.reach());
            assert!(
                f.acts_on_tap_at(x, y0 + 1.0),
                "{}, {kind:?}: inside the box",
                case.name
            );
            if reach > 0.0 {
                let inside = reach - 0.25;
                assert!(
                    f.acts_on_tap_at(x, y0 - inside),
                    "{}, {kind:?}: {inside} dp above the box",
                    case.name
                );
                assert!(
                    f.acts_on_tap_at(x, y1 + inside),
                    "{}, {kind:?}: {inside} dp below the box",
                    case.name
                );
            }
            let past = reach + 1.0;
            assert!(
                !f.acts_on_tap_at(x, y0 - past),
                "{}, {kind:?}: {past} dp above the box misses",
                case.name
            );
            assert!(
                !f.acts_on_tap_at(x, y1 + past),
                "{}, {kind:?}: {past} dp below the box misses",
                case.name
            );
        }
    }
}

#[test]
fn an_icon_button_reaches_the_target_sideways_too() {
    for case in CASES.iter().filter(|c| c.reach() > 0.0) {
        let mut f = fixture(case, Kind::Icon);
        let [x0, y0, x1, y1] = f.bounds();
        assert_eq!(x1 - x0, case.height, "{}: a square", case.name);
        let y = (y0 + y1) / 2.0;
        let inside = case.reach() - 0.25;
        assert!(
            f.acts_on_tap_at(x0 - inside, y),
            "{}: {inside} dp left of it",
            case.name
        );
        assert!(
            f.acts_on_tap_at(x1 + inside, y),
            "{}: {inside} dp right of it",
            case.name
        );
        let past = case.reach() + 1.0;
        assert!(!f.acts_on_tap_at(x0 - past, y), "{}: past it", case.name);
    }
}

/// A field's caret after a tap `above` dp over its box at `dx` dp from its left edge.
fn caret_after_tap_above(case: &Case, dx: f32, above: f32) -> std::ops::Range<usize> {
    let mut f = fixture(case, Kind::Field);
    let [x0, y0, _, _] = f.bounds();
    assert!(f.acts_on_tap_at(x0 + dx, y0 - above), "{}", case.name);
    let buffer = f.buffer;
    f.app.update(|| buffer.with(EditBuffer::selection))
}

/// The field's turn from a point to a caret position is the core's, which takes a point outside
/// the box to the nearest one; so a tap in the outset places the caret as one on the box's edge.
#[test]
fn a_field_tap_in_the_outset_places_the_caret_at_the_edge() {
    for case in CASES.iter().filter(|c| c.reach() > 0.0) {
        let above = case.reach() - 0.25;
        // Right of the text: the end of "hello". Over its first letter: the start.
        assert_eq!(
            caret_after_tap_above(case, 300.0, above),
            5..5,
            "{}",
            case.name
        );
        assert_eq!(
            caret_after_tap_above(case, 17.0, above),
            0..0,
            "{}",
            case.name
        );
        assert_eq!(
            caret_after_tap_above(case, 17.0, 0.0),
            caret_after_tap_above(case, 17.0, above),
            "{}: as a tap on the edge",
            case.name
        );
    }
}

#[test]
fn the_eye_of_a_secret_field_reaches_the_target_too() {
    for case in CASES.iter().filter(|c| c.reach() > 0.0) {
        let mut app = TestApp::from_config(config(), || {
            column((secret_field(signal(EditBuffer::new("pw"))),)).padding_xy(MARGIN, MARGIN)
        });
        app.update(|| set_look(case.look));
        app.app_mut().set_density(case.density);
        app.settle();
        let eye = Finder::role(Role::Button);
        let b = app.node(&eye).bounds_dp;
        assert_eq!(
            (b.y1 - b.y0) as f32,
            case.height,
            "{}: the eye is as tall as the box",
            case.name
        );
        let x = ((b.x0 + b.x1) / 2.0) as f32;
        let shown = |app: &mut TestApp| {
            let u = tree(app.app_mut());
            let (_, eye) = all(&u, Role::Button).remove(0);
            eye.toggled()
        };
        assert_eq!(shown(&mut app), Some(Toggled::False), "{}", case.name);
        app.tap_at(x, b.y0 as f32 - (case.reach() - 0.25));
        assert_eq!(
            shown(&mut app),
            Some(Toggled::True),
            "{}: the eye took the tap",
            case.name
        );
    }
}
