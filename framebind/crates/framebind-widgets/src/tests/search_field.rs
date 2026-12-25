//! The search field: its shape in both looks' tokens, the clear button and Escape, the names it
//! gives accessibility services, and rule 11 on typing and clearing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::Role;
use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, EditBuffer, ElementId, Key, KeyEvent, Modifiers, Signal, View, signal,
};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::premul;
use crate::soft::soft_theme;
use crate::{
    ColorRole, Look, LookInput, SearchStyle, Theme, column, default_theme, search_field, set_look,
    text_field,
};

type Texts = Rc<RefCell<Vec<String>>>;

/// The app of one search field named "Search", its buffer, the log of its `on_change` texts,
/// the enabled flag, and the count of builds.
struct Fixture {
    app: TestApp,
    buffer: Signal<EditBuffer>,
    enabled: Signal<bool>,
    focus: Signal<Option<ElementId>>,
    texts: Texts,
    builds: Rc<Cell<u32>>,
}

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    }
}

type Signals = (Signal<EditBuffer>, Signal<bool>, Signal<Option<ElementId>>);

fn fixture_with(text: &'static str) -> Fixture {
    let texts = Texts::default();
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, keep) = (texts.clone(), builds.clone(), slot.clone());
    let mut app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let (buffer, enabled) = (signal(EditBuffer::new(text)), signal(true));
            keep.set(Some((buffer, enabled, cx.env().focus)));
            count.set(count.get() + 1);
            let log = log.clone();
            column((search_field(buffer)
                .placeholder("Search 10,000 rows")
                .enabled(enabled)
                .on_change(move |t| log.borrow_mut().push(t.to_owned())),))
            .build(cx)
        }
    });
    app.settle();
    let (buffer, enabled, focus) = slot.get().expect("built");
    Fixture {
        app,
        buffer,
        enabled,
        focus,
        texts,
        builds,
    }
}

fn fixture() -> Fixture {
    fixture_with("")
}

/// The box, named "Search" by default.
fn field() -> Finder {
    Finder::label("Search")
}

fn key(app: &mut TestApp, key: Key) -> bool {
    let handled = app
        .app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()));
    app.frame();
    handled
}

fn type_text(app: &mut TestApp, text: &str) {
    for c in text.chars() {
        key(app, Key::Char(c));
    }
    app.settle();
}

fn text_of(f: &mut Fixture) -> String {
    let buffer = f.buffer;
    f.app.update(|| buffer.with(|b| b.text().to_owned()))
}

impl Fixture {
    fn focus_field(&mut self) {
        self.app.tap(&field());
        self.app.settle();
    }

    fn clear_shown(&mut self) -> bool {
        self.app.shows(&Finder::label("Clear search"))
    }
}

// ---- names and the clear button ----

#[test]
fn field_is_named_search_with_its_placeholder() {
    let mut f = fixture();
    let node = f.app.node(&field());
    assert_eq!(node.role, Role::TextInput);
    // The placeholder is drawn, and its own text is not a second node.
    assert_eq!(f.app.nodes(&Finder::label("Search 10,000 rows")).len(), 0);
    let mut named = TestApp::from_config(config(), || {
        column((search_field(signal(EditBuffer::new("")))
            .label("Find notes")
            .clear_label("Empty it"),))
    });
    named.settle();
    assert_eq!(
        named.node(&Finder::label("Find notes")).role,
        Role::TextInput
    );
    assert!(!named.shows(&Finder::label("Search")));
}

#[test]
fn clear_button_shows_only_with_text() {
    let mut f = fixture();
    assert!(!f.clear_shown(), "an empty field has none");
    f.focus_field();
    type_text(&mut f.app, "ab");
    assert_eq!(text_of(&mut f), "ab");
    assert!(f.clear_shown(), "text shows it");
    f.app.tap(&Finder::label("Clear search"));
    f.app.settle();
    assert!(!f.clear_shown(), "emptied, it goes");
    let mut filled = fixture_with("kept");
    assert!(
        filled.clear_shown(),
        "a field that starts with text shows it"
    );
}

#[test]
fn clear_button_empties_and_keeps_focus() {
    let mut f = fixture();
    f.focus_field();
    type_text(&mut f.app, "abc");
    let focus = f.focus;
    let before = f.app.update(|| focus.get_untracked());
    assert!(before.is_some(), "the field has the focus");
    f.app.tap(&Finder::label("Clear search"));
    f.app.settle();
    assert_eq!(text_of(&mut f), "");
    assert_eq!(
        f.app.update(|| focus.get_untracked()),
        before,
        "still focused"
    );
    assert_eq!(
        f.texts.borrow().last().map(String::as_str),
        Some(""),
        "on_change saw it"
    );
}

#[test]
fn clear_button_is_named_and_reachable_by_tab() {
    let mut f = fixture_with("kept");
    let button = f.app.node(&Finder::label("Clear search"));
    assert_eq!(button.role, Role::Button);
    assert!(key(&mut f.app, Key::Tab), "the field");
    assert!(key(&mut f.app, Key::Tab), "the clear button");
    assert!(key(&mut f.app, Key::Enter));
    f.app.settle();
    assert_eq!(text_of(&mut f), "", "Enter on it clears");
}

#[test]
fn a_disabled_field_disables_its_clear_button() {
    let mut f = fixture_with("kept");
    let enabled = f.enabled;
    f.app.update(|| enabled.set(false));
    f.app.settle();
    assert!(f.app.node(&Finder::label("Clear search")).disabled);
    f.app.tap(&Finder::label("Clear search"));
    assert_eq!(text_of(&mut f), "kept", "a tap does nothing");
    f.app.update(|| enabled.set(true));
    f.app.settle();
    f.app.tap(&Finder::label("Clear search"));
    assert_eq!(text_of(&mut f), "");
}

#[test]
fn escape_clears_at_compact() {
    for density in [Density::Compact, Density::Touch] {
        let mut f = fixture();
        f.app.app_mut().set_density(density);
        f.app.settle();
        assert!(!key(&mut f.app, Key::Escape), "nothing to clear: not taken");
        f.focus_field();
        assert!(
            !key(&mut f.app, Key::Escape),
            "focused but empty: not taken"
        );
        type_text(&mut f.app, "abc");
        assert!(key(&mut f.app, Key::Escape), "{density:?}: taken");
        assert_eq!(text_of(&mut f), "");
        let focus = f.focus;
        assert!(
            f.app.update(|| focus.get_untracked()).is_some(),
            "keeps the focus"
        );
    }
}

#[test]
fn escape_is_not_taken_without_the_focus() {
    let mut f = fixture_with("kept");
    assert!(!key(&mut f.app, Key::Escape), "the field has no focus");
    assert_eq!(text_of(&mut f), "kept");
}

// ---- the shape ----

#[test]
fn soft_draws_a_surface_field_with_the_field_border() {
    let mut f = fixture();
    let c = default_theme(false).colors;
    let field = f.app.node(&field()).bounds_dp;
    assert_eq!(field.y1 - field.y0, 44.0, "the text field's height");
    let quad = testing::instances(f.app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] > 300.0)
        .expect("the box");
    assert_eq!(quad.fill, premul(c.surface));
    assert_eq!(quad.border, premul(c.field_border));
    assert_eq!(quad.radii, [12.0; 4], "the text field's radius");
    f.focus_field();
    let quad = testing::instances(f.app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] > 300.0)
        .expect("the box");
    assert_eq!(quad.border, premul(c.primary), "focused");
    assert_eq!(quad.border_width, 2.0);
}

fn capsule_on_fill(input: LookInput) -> Theme {
    let t = soft_theme(input);
    t.with_controls(
        t.controls
            .with_search(SearchStyle::new(true, ColorRole::Fill, None)),
    )
}

#[test]
fn glass_touch_field_is_a_capsule_on_fill() {
    let mut f = fixture();
    f.app.update(|| set_look(Look::new(capsule_on_fill)));
    f.app.settle();
    let c = default_theme(false).colors;
    let quad = testing::instances(f.app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] > 300.0)
        .expect("the box");
    assert_eq!(quad.fill, premul(c.fill));
    assert_eq!(quad.radii, [999.0; 4], "a capsule");
    assert_eq!(quad.border_width, 0.0, "no border");
    f.focus_field();
    let quad = testing::instances(f.app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] > 300.0)
        .expect("the box");
    assert_eq!(
        quad.border_width, 0.0,
        "the capsule keeps its fill and no line"
    );
}

#[test]
fn a_plain_text_field_has_no_search_slots() {
    let mut app = TestApp::from_config(config(), || {
        column((text_field(signal(EditBuffer::new("kept"))).placeholder("Name"),))
    });
    app.settle();
    assert_eq!(
        app.nodes(&Finder::role(Role::Button)).len(),
        0,
        "no clear button"
    );
    let c = default_theme(false).colors;
    let quad = testing::instances(app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] > 300.0)
        .expect("the box");
    assert_eq!(quad.fill, premul(c.surface));
    assert_eq!(quad.radii, [12.0; 4]);
    let field = app.node(&Finder::label("Name")).bounds_dp;
    // The text field's own start padding of `SPACE.l`: no magnifier room.
    let glyph_x = testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.bounds[0])
        .fold(f32::MAX, f32::min);
    assert!(glyph_x < field.x0 as f32 + 20.0, "{glyph_x}");
}

#[test]
fn the_text_starts_after_the_magnifier() {
    let mut f = fixture_with("kept");
    let field = f.app.node(&field()).bounds_dp;
    let mut xs: Vec<f32> = testing::instances(f.app.scene())
        .glyphs
        .iter()
        .map(|g| g.bounds[0])
        .collect();
    xs.sort_by(f32::total_cmp);
    // The magnifier is the first glyph, 12 dp in; the text follows an 18 dp icon and an 8 dp gap.
    assert_eq!(xs[0], field.x0 as f32 + 12.0, "the magnifier");
    let text = xs.into_iter().find(|x| *x > field.x0 as f32 + 12.0 + 17.0);
    assert!(text.is_some_and(|x| x >= field.x0 as f32 + 12.0 + 18.0 + 8.0 - 1.0));
}

// ---- rule 11 and the look ----

#[test]
fn icon_and_text_follow_font_scale_without_rebuild() {
    let mut f = fixture_with("kept");
    let height = |f: &mut Fixture| {
        let b = f.app.node(&field()).bounds_dp;
        b.y1 - b.y0
    };
    let (counts, builds, plain) = (f.app.counts(), f.builds.get(), height(&mut f));
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    f.app.app_mut().set_font_scale(3.0);
    f.app.settle();
    assert!(
        height(&mut f) > plain,
        "a larger font makes the field taller"
    );
    let now = f.app.counts();
    assert_eq!(now.live_elements, counts.live_elements);
    assert_eq!(now.live_reactive_nodes, counts.live_reactive_nodes);
    assert_eq!(f.builds.get(), builds, "nothing rebuilt");
}

#[test]
fn search_field_at_rest_wants_no_frame() {
    let mut f = fixture();
    f.app.assert_at_rest();
    f.app.assert_steady();
    let mut filled = fixture_with("kept");
    filled.app.assert_at_rest();
    filled.app.assert_steady();
}

/// The heap operations of the frame after the first key (it builds the clear button) and after
/// the clear button empties a field that holds three characters. Found by running them once.
/// 265 and 174 on rustybuzz 0.20.1: 3 layouts and 1 shaped run, then 3 layouts, with the Latin
/// fixture font 10 operations fewer a layout and 6 a run on harfrust (2026-12-12). 229 before
/// each font kept its shape plans (2026-12-15): the one run finds its plan, 27 fewer. 202
/// before a run's glyphs went straight into the paragraph's list (2026-12-15): 2 fewer. 200
/// and 144 before effect and memo reruns kept their lists' room (2026-12-17).
const FIRST_KEY_OPS: u64 = 126;
const CLEAR_OPS: u64 = 70;

#[test]
fn typing_costs_what_a_text_field_costs() {
    // The second key: the clear button exists already, so a key costs a plain field's.
    let cost = |search: bool| {
        let mut app = TestApp::from_config(config(), move || {
            move |cx: &mut BuildCx| -> ElementId {
                let buffer = signal(EditBuffer::new(""));
                if search {
                    column((search_field(buffer),)).build(cx)
                } else {
                    column((text_field(buffer).placeholder("Search"),)).build(cx)
                }
            }
        });
        app.settle();
        app.tap(&field());
        app.settle();
        key(&mut app, Key::Char('a'));
        app.settle();
        app.app_mut()
            .key_event(KeyEvent::new(Key::Char('b'), Modifiers::default()));
        heap::count(|| app.frame()).1
    };
    assert_eq!(cost(true), cost(false));
}

#[test]
fn first_key_and_clearing_cost_their_pinned_counts() {
    let mut f = fixture();
    f.focus_field();
    f.app
        .app_mut()
        .key_event(KeyEvent::new(Key::Char('a'), Modifiers::default()));
    let (_, first) = heap::count(|| f.app.frame());
    assert_eq!(
        first, FIRST_KEY_OPS,
        "the first key builds the clear button"
    );
    f.app.settle();
    type_text(&mut f.app, "bc");
    f.app.tap(&Finder::label("Clear search"));
    let (_, clear) = heap::count(|| f.app.frame());
    assert_eq!(clear, CLEAR_OPS, "the frame that follows the clear");
    f.app.settle();
    // The focused field's caret blinks on a timer, so only the next frame is checked.
    assert!(!f.app.frame(), "no frame is wanted once it settles");
}
