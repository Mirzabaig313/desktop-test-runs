use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, NodeId, Role};
use framebind_core::testing::AppCounts;
use framebind_core::{
    Adjust, App, BackEvent, BuildCx, Dimension, EditBuffer, Key, KeyEvent, LayoutStyle, Modifiers,
    PlatformRequest, PointerButton, PointerEvent, PointerPhase, RangeValue, Role as CoreRole,
    Semantics, Signal, View, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;
use framebind_test::heap;

use super::accessibility::{act, all, only, summary, tree};
use super::{Slot, button_node, painter, probe};
use crate::{
    SwipeEdge, button, column, default_theme, scroll_view, swipe_row, text, text_field,
    virtual_list,
};

const MS: i64 = 1_000_000;
const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};

/// An app 400 × 800 dp at scale 1 over `root`, painted once.
fn app<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> App {
    let mut app = App::new(painter(), root);
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    app
}

/// A box `h` dp tall.
fn block(h: f32) -> impl View {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(h),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}

/// The tree's focus: the focused element's node.
fn focus(app: &mut App) -> NodeId {
    tree(app).focus
}

/// The one text input's node, of `role`.
fn field_node(app: &mut App, role: Role) -> NodeId {
    only(&tree(app), role).0
}

/// Whether the keyboard was started since the last call.
fn started(app: &mut App) -> bool {
    app.take_requests()
        .iter()
        .any(|r| matches!(r, PlatformRequest::StartInput { .. }))
}

/// The buffer's selection, as (anchor, focus).
fn selection(app: &mut App, b: Signal<EditBuffer>) -> (usize, usize) {
    app.update(move || b.with(|b| (b.anchor(), b.focus())))
}

/// The focus-ring quads of a frame drawn at `ms`: no fill, a border 2 dp wide, in the
/// look's focus colour.
fn rings(app: &mut App, ms: i64) -> Vec<QuadInstance> {
    let Some(frame) = app.frame(ms * MS) else {
        return Vec::new();
    };
    let color = to_linear_premul(default_theme(false).colors.focus);
    testing::instances(&frame.scene)
        .quads
        .into_iter()
        .filter(|q| q.fill[3] == 0.0 && q.border == color && q.border_width == 2.0)
        .collect()
}

fn tap(app: &mut App, x: f32, y: f32) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
}

#[test]
fn tab_cycles_through_buttons_and_fields() {
    let mut app = app(|| {
        column((
            button(|| "A".to_string()).on_tap(|| {}),
            // No handler: disabled, so it is passed over.
            button(|| "Off".to_string()),
            button(|| "B".to_string()).on_tap(|| {}),
            button(|| "C".to_string()).on_tap(|| {}),
            text_field(signal(EditBuffer::new("x"))).placeholder("Name"),
        ))
    });
    let [a, b, c] = ["A", "B", "C"].map(|l| button_node(&mut app, l));
    let field = field_node(&mut app, Role::TextInput);
    for (n, expected) in [a, b, c, field, a].into_iter().enumerate() {
        assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)), "Tab {n}");
        assert_eq!(
            focus(&mut app),
            expected,
            "Tab {n}: {:?}",
            summary(&tree(&mut app))
        );
        // The field takes the keyboard as it takes the focus.
        assert_eq!(started(&mut app), expected == field, "Tab {n}");
    }
    for expected in [field, c, b, a] {
        assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
        assert_eq!(focus(&mut app), expected);
    }
}

/// `make(buffer)` with buttons "Above" and "Below" around it, and the buffer.
fn between<V: View + 'static>(
    initial: &'static str,
    make: impl FnOnce(Signal<EditBuffer>) -> V + 'static,
) -> (App, Signal<EditBuffer>) {
    let out: Rc<Cell<Option<Signal<EditBuffer>>>> = Rc::default();
    let o = out.clone();
    let app = app(move || {
        let buffer = signal(EditBuffer::new(initial));
        o.set(Some(buffer));
        column((
            button(|| "Above".to_string()).on_tap(|| {}),
            make(buffer),
            button(|| "Below".to_string()).on_tap(|| {}),
        ))
    });
    (app, out.get().expect("built"))
}

#[test]
fn dpad_leaves_a_one_line_field() {
    let (mut app, buffer) = between("abc", |b| text_field(b).placeholder("Name"));
    let [above, below] = ["Above", "Below"].map(|l| button_node(&mut app, l));
    let field = field_node(&mut app, Role::TextInput);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), field);
    app.update(move || buffer.update(|b| b.set_caret(1)));

    // Left and Right stay the caret's.
    assert!(app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert_eq!(selection(&mut app, buffer), (0, 0));
    assert_eq!(focus(&mut app), field);
    // Down and Up leave, and the caret stays where it was.
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(focus(&mut app), below);
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(focus(&mut app), field);
    assert_eq!(selection(&mut app, buffer), (0, 0));
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(focus(&mut app), above);
    // With Shift they still select, as before.
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(focus(&mut app), field);
    assert!(app.key_event(KeyEvent::new(Key::Down, SHIFT)));
    assert_eq!(selection(&mut app, buffer), (0, 3));
    assert_eq!(focus(&mut app), field);
}

#[test]
fn dpad_moves_caret_inside_multiline_until_edge() {
    let (mut app, buffer) = between("one\ntwo\nsix", |b| {
        text_field(b).multiline(3, None).placeholder("Notes")
    });
    let [above, below] = ["Above", "Below"].map(|l| button_node(&mut app, l));
    let field = field_node(&mut app, Role::MultilineTextInput);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), field);
    app.update(move || buffer.update(|b| b.set_caret(0)));

    // Down goes through the lines, then out from the last one.
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(selection(&mut app, buffer), (4, 4));
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(selection(&mut app, buffer), (8, 8));
    assert_eq!(focus(&mut app), field);
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(focus(&mut app), below);
    assert_eq!(
        selection(&mut app, buffer),
        (8, 8),
        "leaving moves no caret"
    );

    // Back in, Up climbs to the first line, then leaves; a selection collapses first.
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(focus(&mut app), field);
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(selection(&mut app, buffer), (4, 4));
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(selection(&mut app, buffer), (0, 0));
    assert_eq!(focus(&mut app), field);
    app.update(move || buffer.update(|b| b.select(0, 2)));
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(selection(&mut app, buffer), (0, 0));
    assert_eq!(focus(&mut app), field);
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(focus(&mut app), above);
}

#[test]
fn enter_and_space_activate_a_focused_button() {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app = app(move || {
        column((
            text(|| "Title".to_string()),
            button(|| "Save".to_string()).on_tap(move || t.set(t.get() + 1)),
        ))
    });
    // Nothing focused yet: the system's.
    assert!(!app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert!(!app.key_event(KeyEvent::new(Key::Char(' '), NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), button_node(&mut app, "Save"));
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(taps.get(), 1);
    assert!(app.key_event(KeyEvent::new(Key::Char(' '), NONE)));
    assert_eq!(taps.get(), 2);
    // Other keys on a button are the system's.
    assert!(!app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(!app.key_event(KeyEvent::new(Key::Escape, NONE)));
    assert_eq!(taps.get(), 2);
}

#[test]
fn focus_ring_only_after_key_input() {
    let mut app = app(|| {
        column((
            button(|| "Go".to_string()).on_tap(|| {}),
            text_field(signal(EditBuffer::new("x"))).placeholder("Name"),
        ))
    });
    assert!(rings(&mut app, 16).is_empty());
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let ring = rings(&mut app, 32);
    assert_eq!(ring.len(), 1, "a Tab shows it");
    let go = button_node(&mut app, "Go");
    let u = tree(&mut app);
    let b = &u.nodes.iter().find(|(n, _)| *n == go).expect("Go").1;
    let b = b.bounds().expect("bounds");
    let (x, y) = (b.x0 as f32, b.y0 as f32);
    let (w, h) = ((b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
    // Full width, at the window's edge: 2 dp out would be cut, so it lies over the box's
    // own outer 2 dp.
    assert_eq!(x, 0.0);
    assert_eq!(ring[0].bounds, [x, y, w, h], "inside the box");

    // A tap goes back to touch mode.
    tap(&mut app, x + 4.0, y + 4.0);
    assert!(rings(&mut app, 48).is_empty(), "gone after a tap");
    // The field shows its focus by its own border, never a ring.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), field_node(&mut app, Role::TextInput));
    assert!(rings(&mut app, 64).is_empty());
    assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
    assert_eq!(rings(&mut app, 80).len(), 1);
}

#[test]
fn focus_ring_shows_on_a_swipe_rows_content() {
    let mut app = app(|| {
        column((swipe_row(button(|| "Mail".to_string()).on_tap(|| {}))
            .on_swipe(crate::SwipeEdge::Start, || {}),))
    });
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), button_node(&mut app, "Mail"));
    let ring = rings(&mut app, 16);
    assert_eq!(ring.len(), 1);
    // The row clips its content only while it slides: at rest the ring is not cut.
    let [x, y, w, h] = ring[0].bounds;
    let [cx, cy, cw, ch] = ring[0].clip;
    assert!(
        cx <= x && cy <= y && cx + cw >= x + w && cy + ch >= y + h,
        "{:?} clips {:?}",
        ring[0].clip,
        ring[0].bounds
    );
}

#[test]
fn tab_reveals_focused_child_of_scroll_view() {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        let offset = signal(0.0_f32);
        o.set(Some(offset));
        // "Far" is cut by the bottom edge: 780..828 in an 800 dp viewport.
        column((scroll_view((
            block(780.0),
            button(|| "Far".to_string()).on_tap(|| {}),
            block(400.0),
        ))
        .offset(offset),))
    });
    let offset = out.get().expect("built");
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), button_node(&mut app, "Far"));
    for ms in 1..4 {
        app.frame(ms * 16 * MS);
    }
    let o = app.update(move || offset.get_untracked());
    let far = button_node(&mut app, "Far");
    let u = tree(&mut app);
    let bottom = &u.nodes.iter().find(|(n, _)| *n == far).expect("Far").1;
    let bottom = bottom.bounds().expect("bounds").y1;
    assert!(o > 0.0, "scrolled");
    assert!(
        (bottom + 16.0 - 800.0).abs() < 0.05,
        "the button plus 16 dp shows: offset {o}, bottom {bottom}"
    );
}

#[test]
fn tab_pages_a_scroll_view_to_reach_what_is_below() {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        let offset = signal(0.0_f32);
        o.set(Some(offset));
        // "Far" starts at the bottom edge: not painted, so not reached until a page.
        column((scroll_view((
            button(|| "Top".to_string()).on_tap(|| {}),
            block(756.0),
            button(|| "Far".to_string()).on_tap(|| {}),
            block(800.0),
        ))
        .offset(offset),))
    });
    let offset = out.get().expect("built");
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), button_node(&mut app, "Top"));
    // The scroller has more below: a page instead of wrapping to "Top" again.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(app.update(move || offset.get_untracked()), 752.0);
    // Once it is painted, the focus goes on to what the page brought in.
    assert_eq!(focus(&mut app), button_node(&mut app, "Top"), "not before");
    app.frame(16 * MS);
    let far = button_node(&mut app, "Far");
    assert_eq!(focus(&mut app), far);
    // And back up the same way.
    assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
    assert_eq!(app.update(move || offset.get_untracked()), 0.0);
    app.frame(32 * MS);
    assert_eq!(focus(&mut app), button_node(&mut app, "Top"));
    // Any input before the paint cancels the step: a page, then a tap, then the paint.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(app.update(move || offset.get_untracked()), 752.0);
    tap(&mut app, 390.0, 790.0);
    app.frame(48 * MS);
    // Still on "Top", scrolled away: the tree's focus is the window, not "Far".
    assert_eq!(focus(&mut app), NodeId(0), "left where it was");
    assert!(tree(&mut app).nodes.iter().any(|(n, _)| *n == far));
}

/// The node of `role` labelled `label` that the keyboard can focus (an action button a
/// row offers a service has the same label, and only a click).
fn focusable_button(app: &mut App, label: &str) -> Option<NodeId> {
    let u = tree(app);
    all(&u, Role::Button)
        .into_iter()
        .find(|(_, n)| n.label() == Some(label) && n.supports_action(Action::Focus))
        .map(|(id, _)| id)
}

fn offset_of(app: &mut App, s: Signal<f32>) -> f32 {
    app.update(move || s.get_untracked())
}

// ---- scrollers as focus stops ----

#[test]
fn text_only_scroll_view_takes_the_focus_and_pages() {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        let offset = signal(0.0_f32);
        o.set(Some(offset));
        column((scroll_view((text(|| "Terms".to_string()), block(2_000.0))).offset(offset),))
    });
    let offset = out.get().expect("built");
    let u = tree(&mut app);
    let (scroller, node) = only(&u, Role::ScrollView);
    assert!(
        node.supports_action(Action::Focus),
        "a stop: {:?}",
        summary(&u)
    );
    assert!(!node.supports_action(Action::Click));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), scroller);
    // Tab pages it while it has more, and the focus stays on it.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(offset_of(&mut app, offset), 752.0);
    app.frame(16 * MS);
    assert_eq!(focus(&mut app), scroller);
    // Down too, to the end; Up goes back.
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    let end = offset_of(&mut app, offset);
    assert!(end > 752.0);
    app.frame(32 * MS);
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(offset_of(&mut app, offset), end - 752.0);
    app.frame(48 * MS);
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(offset_of(&mut app, offset), 0.0);
    app.frame(64 * MS);
    // At the top, nothing else to go to: Up is the system's.
    assert!(!app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(focus(&mut app), scroller);
    // A service may focus it too.
    assert!(act(&mut app, scroller, Action::Focus));
}

#[test]
fn button_below_a_first_screen_of_text_is_reached() {
    let mut app = app(|| {
        column((scroll_view((
            text(|| "A long read".to_string()),
            block(900.0),
            button(|| "Agree".to_string()).on_tap(|| {}),
        )),))
    });
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), only(&tree(&mut app), Role::ScrollView).0);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)), "pages");
    app.frame(16 * MS);
    assert_eq!(
        focus(&mut app),
        button_node(&mut app, "Agree"),
        "what the page brought in"
    );
    // With a control showing inside, the scroller is no stop of its own.
    let u = tree(&mut app);
    assert!(!only(&u, Role::ScrollView).1.supports_action(Action::Focus));
}

#[test]
fn tab_through_virtual_list_builds_and_drops_rows() {
    let mut app = app(|| {
        column((virtual_list(
            || 200,
            48.0,
            |i| -> Box<dyn View> {
                if i % 20 == 0 {
                    Box::new(button(move || format!("Row {i}")).on_tap(|| {}))
                } else {
                    Box::new(text(move || format!("Row {i}")))
                }
            },
        ),))
    });
    let start = AppCounts::of(&app).live_elements;
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let row0 = button_node(&mut app, "Row 0");
    assert_eq!(focus(&mut app), row0);
    for (n, ms) in [(20, 16), (40, 32), (60, 48)] {
        assert!(
            app.key_event(KeyEvent::new(Key::Tab, NONE)),
            "pages to row {n}"
        );
        app.frame(ms * MS);
        assert_eq!(
            focus(&mut app),
            button_node(&mut app, &format!("Row {n}")),
            "{:?}",
            summary(&tree(&mut app))
        );
    }
    // Row 0 was let go long ago, and the list holds about a screen of rows.
    assert!(tree(&mut app).nodes.iter().all(|(id, _)| *id != row0));
    let live = AppCounts::of(&app).live_elements;
    assert!(live <= start + 8, "bounded: {start} then {live}");
    // And back.
    assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
    app.frame(64 * MS);
    assert_eq!(focus(&mut app), button_node(&mut app, "Row 40"));
}

// ---- the ring over its neighbours ----

#[test]
fn full_width_row_ring_shows_inside_its_clip() {
    let mut app = app(|| {
        column((scroll_view((
            button(|| "One".to_string()).on_tap(|| {}),
            button(|| "Two".to_string()).on_tap(|| {}),
        )),))
    });
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let one = button_node(&mut app, "One");
    let u = tree(&mut app);
    let b = u
        .nodes
        .iter()
        .find(|(n, _)| *n == one)
        .expect("One")
        .1
        .bounds()
        .expect("bounds");
    let frame = app.frame(16 * MS).expect("the ring repaints");
    let quads = testing::instances(&frame.scene).quads;
    let color = to_linear_premul(default_theme(false).colors.focus);
    let last = quads.last().expect("quads");
    assert!(
        last.fill[3] == 0.0 && last.border == color && last.border_width == 2.0,
        "nothing is painted after the ring: {last:?}"
    );
    let [x, y, w, h] = last.bounds;
    let [cx, cy, cw, ch] = last.clip;
    for (edge, inside) in [
        ("left", x >= cx),
        ("top", y >= cy),
        ("right", x + w <= cx + cw),
        ("bottom", y + h <= cy + ch),
    ] {
        assert!(
            inside,
            "{edge} edge inside the clip: {:?} in {:?}",
            last.bounds, last.clip
        );
    }
    assert_eq!(
        last.bounds,
        [
            b.x0 as f32,
            b.y0 as f32,
            (b.x1 - b.x0) as f32,
            (b.y1 - b.y0) as f32
        ],
        "over the box's own outer 2 dp"
    );
}

// ---- repeats and soft keys ----

#[test]
fn held_enter_on_a_button_clicks_once() {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app = app(move || {
        column((
            button(|| "Save".to_string()).on_tap(move || t.set(t.get() + 1)),
            button(|| "Next".to_string()).on_tap(|| {}),
        ))
    });
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let held = |key| KeyEvent::new(key, NONE).with_repeat(true);
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    for _ in 0..4 {
        assert!(app.key_event(held(Key::Enter)), "a repeat is taken");
        assert!(app.key_event(held(Key::Char(' '))));
    }
    assert_eq!(taps.get(), 1, "one press, one click");
    // An arrow's repeats still move.
    assert!(app.key_event(held(Key::Down)));
    assert_eq!(focus(&mut app), button_node(&mut app, "Next"));
}

#[test]
fn soft_keys_stay_in_fields_and_tab_between_them() {
    let mut app = app(|| {
        column((
            text_field(signal(EditBuffer::new("a"))).placeholder("A"),
            button(|| "Go".to_string()).on_tap(|| {}),
            text_field(signal(EditBuffer::new("b"))).placeholder("B"),
        ))
    });
    let soft = |key, mods| KeyEvent::new(key, mods).with_soft(true);
    let fields: Vec<NodeId> = all(&tree(&mut app), Role::TextInput)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let (a, b) = (fields[0], fields[1]);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), a);
    // A soft keyboard's Tab skips the button; its Up and Down keep to the caret.
    assert!(app.key_event(soft(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), b);
    assert!(app.key_event(soft(Key::Tab, SHIFT)));
    assert_eq!(focus(&mut app), a);
    assert!(app.key_event(soft(Key::Down, NONE)));
    assert!(app.key_event(soft(Key::Up, NONE)));
    assert_eq!(focus(&mut app), a);
    // A hardware Down leaves.
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(focus(&mut app), button_node(&mut app, "Go"));
}

#[test]
fn edits_leave_touch_mode_alone() {
    let go = Slot::default();
    let g = go.clone();
    let out: Rc<Cell<Option<Signal<Option<framebind_core::ElementId>>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        move |cx: &mut BuildCx| {
            o.set(Some(cx.env().focus));
            column((
                text_field(signal(EditBuffer::new("a"))).placeholder("A"),
                probe(button(|| "Go".to_string()).on_tap(|| {}), &g),
            ))
            .build(cx)
        }
    });
    let focus_signal = out.get().expect("built");
    // A tap focuses the field, in touch mode; typing and caret keys keep it so.
    tap(&mut app, 100.0, 24.0);
    assert!(app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Left, NONE)));
    let go = go.get().expect("built");
    app.update(move || focus_signal.set(Some(go)));
    assert!(rings(&mut app, 16).is_empty(), "no key mode from edits");
    // A move from the keyboard is key mode.
    assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focus(&mut app), button_node(&mut app, "Go"));
    assert_eq!(rings(&mut app, 32).len(), 1);
}

// ---- a swipe row's context sheet ----

type Log = Rc<std::cell::RefCell<Vec<&'static str>>>;

/// A row "Mail" with Archive (start) and an unnamed end action, then a plain row.
fn mail(log: &Log) -> App {
    let (a, b) = (log.clone(), log.clone());
    app(move || {
        column((
            swipe_row(button(|| "Mail".to_string()).on_tap(|| {}))
                .on_swipe(SwipeEdge::Start, move || a.borrow_mut().push("archive"))
                .button_label(SwipeEdge::Start, || "Archive".to_string())
                .on_swipe(SwipeEdge::End, move || b.borrow_mut().push("end")),
            swipe_row(button(|| "Plain".to_string()).on_tap(|| {})),
        ))
    })
}

#[test]
fn context_key_opens_a_rows_actions_and_enter_runs_one() {
    let log: Log = Rc::default();
    let mut app = mail(&log);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let row = button_node(&mut app, "Mail");
    assert_eq!(focus(&mut app), row);
    assert_eq!(focusable_button(&mut app, "Archive"), None, "closed");

    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    app.frame(16 * MS);
    let archive = focusable_button(&mut app, "Archive").expect("the sheet's button");
    assert_eq!(focus(&mut app), archive, "on its first action");
    assert!(focusable_button(&mut app, "Swipe end").is_some());
    // Enter runs it once, closes the sheet and gives the focus back.
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(*log.borrow(), ["archive"]);
    app.frame(32 * MS);
    assert_eq!(focusable_button(&mut app, "Archive"), None);
    assert_eq!(focus(&mut app), row);
}

#[test]
fn back_or_focus_elsewhere_closes_a_rows_sheet() {
    let log: Log = Rc::default();
    let mut app = mail(&log);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let row = button_node(&mut app, "Mail");
    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    app.frame(16 * MS);
    assert!(app.can_go_back(), "Back is the sheet's while it is open");
    assert!(app.back(BackEvent::Invoked));
    app.frame(32 * MS);
    assert_eq!(focusable_button(&mut app, "Archive"), None);
    assert_eq!(focus(&mut app), row);
    assert!(!app.can_go_back(), "and the app's again once closed");

    // Tab on out of it closes it too, the focus where it went.
    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    app.frame(48 * MS);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    app.frame(64 * MS);
    assert_eq!(focusable_button(&mut app, "Archive"), None);
    assert_eq!(focus(&mut app), button_node(&mut app, "Plain"));
    assert!(log.borrow().is_empty(), "nothing ran");
    // A row with no actions takes no context-menu key.
    assert!(!app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
}

#[test]
fn a_right_press_elsewhere_closes_a_rows_sheet() {
    let log: Log = Rc::default();
    let mut app = mail(&log);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    app.frame(16 * MS);
    assert!(focusable_button(&mut app, "Archive").is_some(), "open");
    let down = PointerEvent::touch(PointerPhase::Down, 0, 200.0, 700.0, 20 * MS);
    app.pointer(down.with_button(PointerButton::Secondary));
    app.frame(32 * MS);
    assert_eq!(focusable_button(&mut app, "Archive"), None);
    assert!(log.borrow().is_empty(), "nothing ran");
}

#[test]
fn a_page_that_leaves_the_focus_showing_keeps_it_there() {
    let mut app = app(|| {
        column((
            button(|| "Header".to_string()).on_tap(|| {}),
            // The viewport is 752 dp: "First" ends in its last 48 dp, so a page leaves it
            // partly in view, and nothing new comes with the first page.
            scroll_view((
                block(680.0),
                button(|| "First".to_string()).on_tap(|| {}),
                block(1_000.0),
                button(|| "Last".to_string()).on_tap(|| {}),
                block(800.0),
            )),
        ))
    });
    let header = button_node(&mut app, "Header");
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let first = button_node(&mut app, "First");
    assert_eq!(focus(&mut app), first);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)), "pages");
    app.frame(16 * MS);
    // The scroller is no stop (First still shows in it): the focus stays on First.
    assert_eq!(focus(&mut app), first, "{:?}", summary(&tree(&mut app)));
    // The next Tab goes on, never back to the header.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    app.frame(32 * MS);
    let now = focus(&mut app);
    assert_ne!(now, header);
    assert_eq!(now, button_node(&mut app, "Last"));
}

#[test]
fn a_closed_sheet_has_no_node() {
    let log: Log = Rc::default();
    let mut app = mail(&log);
    let u = tree(&mut app);
    // The row: the node holding the "Archive" action button.
    let archive = all(&u, Role::Button)
        .into_iter()
        .find(|(_, n)| n.label() == Some("Archive"))
        .expect("the action")
        .0;
    let row = &u
        .nodes
        .iter()
        .find(|(_, n)| n.children().contains(&archive))
        .expect("the row")
        .1;
    let roles: Vec<Role> = row
        .children()
        .iter()
        .map(|c| {
            u.nodes
                .iter()
                .find(|(n, _)| n == c)
                .expect("child")
                .1
                .role()
        })
        .collect();
    assert_eq!(
        roles,
        [Role::Button, Role::Button, Role::Button],
        "{:?}",
        summary(&u)
    );
}

#[test]
fn enter_right_after_the_context_key_runs_the_first_action() {
    let log: Log = Rc::default();
    let mut app = mail(&log);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let row = button_node(&mut app, "Mail");
    // No frame between: the sheet's buttons were built but never painted.
    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    assert!(
        app.key_event(KeyEvent::new(Key::Enter, NONE)),
        "the first action, not the system's"
    );
    assert_eq!(*log.borrow(), ["archive"]);
    app.frame(16 * MS);
    assert_eq!(*log.borrow(), ["archive"], "once");
    assert_eq!(focusable_button(&mut app, "Archive"), None);
    assert_eq!(focus(&mut app), row);
}

/// The heap operations of one key a focused element claims (`BuildCx::on_key`), the key event
/// alone, once key mode is on. Found by running the test once.
const CLAIMED_KEY_OPS: u64 = 0;

#[test]
fn a_claimed_key_costs_its_pinned_count() {
    let steps = Rc::new(Cell::new(0_u32));
    let s = steps.clone();
    let mut app = app(move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let stepper = cx.element();
            cx.bind_layout(stepper, || LayoutStyle {
                height: Dimension::Dp(48.0),
                ..LayoutStyle::default()
            });
            cx.on_tap(stepper, || {});
            cx.on_key(stepper, move |e| {
                let claimed = e.key == Key::Right;
                if claimed {
                    s.set(s.get() + 1);
                }
                claimed
            });
            cx.set_children(root, &[stepper]);
            root
        }
    });
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    app.frame(16 * MS);
    let right = KeyEvent::new(Key::Right, NONE);
    assert!(app.key_event(right), "the first claim");
    app.frame(32 * MS);
    let (taken, ops) = heap::count(|| app.key_event(right));
    assert!(taken);
    assert_eq!(steps.get(), 2);
    assert_eq!(ops, CLAIMED_KEY_OPS, "one claimed key");
}

/// The heap operations of an arrow on a focused adjustable element whose handler writes a
/// signal in place (see `adjust_key` in `framebind-core`).
const ADJUST_KEY_OPS: u64 = 0;
/// The heap operations of a service's `Increment` on an adjustable element.
const INCREMENT_ACTION_OPS: u64 = 0;
/// The heap operations of an arrow that moves the focus off a plain tappable element: the
/// same before and after the adjustable step joined the key routing (25 before effect and memo
/// reruns kept their lists' room, 2026-12-17).
const FOCUS_ARROW_OPS: u64 = 15;

/// An app over one 48 dp tall adjustable element, 50 in 0 to 100, whose handler adds one to
/// the returned signal in place for an `Increment`.
fn adjustable_app() -> (App, Signal<u32>) {
    let made: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let m = made.clone();
    let app = app(move || {
        move |cx: &mut BuildCx| {
            let level = signal(0_u32);
            m.set(Some(level));
            let root = cx.element();
            let slider = cx.element();
            cx.bind_layout(slider, || LayoutStyle {
                height: Dimension::Dp(48.0),
                ..LayoutStyle::default()
            });
            cx.on_adjust(slider, move |a| {
                if a == Adjust::Increment {
                    level.update(|n| *n += 1);
                }
            });
            cx.bind_semantics(slider, || Semantics {
                role: CoreRole::Slider,
                label: Some("Level".to_owned()),
                range: Some(RangeValue::new(50.0, 0.0, 100.0)),
                ..Semantics::default()
            });
            cx.set_children(root, &[slider]);
            root
        }
    });
    let level = made.take().expect("built");
    (app, level)
}

#[test]
fn an_adjust_key_costs_its_pinned_count() {
    let (mut app, level) = adjustable_app();
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    app.frame(16 * MS);
    let right = KeyEvent::new(Key::Right, NONE);
    assert!(app.key_event(right), "the first step");
    app.frame(32 * MS);
    let (taken, ops) = heap::count(|| app.key_event(right));
    assert!(taken);
    assert_eq!(app.update(|| level.get_untracked()), 2);
    assert_eq!(ops, ADJUST_KEY_OPS, "one adjust key");
}

#[test]
fn an_increment_action_costs_its_pinned_count() {
    let (mut app, level) = adjustable_app();
    let (slider, _) = only(&tree(&mut app), Role::Slider);
    assert!(
        act(&mut app, slider, Action::Increment),
        "the first increment"
    );
    app.frame(16 * MS);
    let (ran, ops) = heap::count(|| act(&mut app, slider, Action::Increment));
    assert!(ran);
    assert_eq!(app.update(|| level.get_untracked()), 2);
    assert_eq!(ops, INCREMENT_ACTION_OPS, "one increment");
}

#[test]
fn a_focus_arrow_costs_its_pinned_count() {
    let mut app = app(|| {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let boxes = [cx.element(), cx.element()];
            for b in boxes {
                cx.bind_layout(b, || LayoutStyle {
                    height: Dimension::Dp(48.0),
                    ..LayoutStyle::default()
                });
                cx.on_tap(b, || {});
            }
            cx.set_children(root, &boxes);
            root
        }
    });
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    app.frame(16 * MS);
    let (down, up) = (KeyEvent::new(Key::Down, NONE), KeyEvent::new(Key::Up, NONE));
    assert!(app.key_event(down), "the first move");
    app.frame(32 * MS);
    assert!(app.key_event(up), "back");
    app.frame(48 * MS);
    let (moved, ops) = heap::count(|| app.key_event(down));
    assert!(moved);
    assert_eq!(ops, FOCUS_ARROW_OPS, "one focus move");
}
