use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, ActionRequest, TreeId};
use framebind_layout::{Dimension, LayoutStyle};
use framebind_render::color::Rgba;
use framebind_text::{EditBuffer, Font, TextPainter, TextStyle};

use super::{RangeValue, Role, ScrollStep, Semantics};
use crate::{
    App, BuildCx, Capitalize, EditColors, Editable, ElementId, EnterAction, InputConfig, InputKind,
    TextInputConfig, Visual, create_scope, signal,
};

const FONT: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");
const INK: Rgba = Rgba(255, 255, 255, 255);
const SECOND_NS: i64 = 1_000_000_000;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn style() -> (TextStyle, Rgba) {
    (TextStyle::new(16.0).with_line_height(1.25), INK)
}

fn sized(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

fn colors() -> EditColors {
    EditColors {
        caret: INK,
        selection: INK,
        composing: INK,
    }
}

/// An element made in a scope that is gone by the time it is returned.
fn dead_element(cx: &mut BuildCx) -> ElementId {
    let scope = create_scope(None);
    let dead = scope.run(|| cx.element());
    scope.dispose();
    dead
}

/// Lays the app out and paints it once, so later frames show only what changed.
fn first_frame(app: &mut App) {
    app.set_viewport(400, 400, 1.0);
    assert!(app.frame(0).is_some());
}

#[test]
fn semantics_binding_updates_and_marks_dirty() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || sized(100.0, 100.0));
            let on = signal(false);
            let label = signal("Wi-Fi");
            cx.bind_semantics(root, move || Semantics {
                role: Role::Switch,
                label: Some(label.get().to_owned()),
                toggled: Some(on.get()),
                ..Semantics::default()
            });
            o.set(Some((root, on, label)));
            root
        }
    });
    let (root, on, label) = out.get().expect("built");
    first_frame(&mut app);
    assert!(app.take_a11y_dirty(), "a new tree is dirty");
    assert!(!app.take_a11y_dirty());
    assert_eq!(
        app.semantics_of(root),
        Some(Semantics {
            role: Role::Switch,
            label: Some("Wi-Fi".into()),
            toggled: Some(false),
            ..Semantics::default()
        })
    );

    app.update(|| on.set(true));
    assert_eq!(app.semantics_of(root).expect("alive").toggled, Some(true));
    assert!(app.take_a11y_dirty());
    // Neither a relayout nor a repaint: no frame is wanted.
    assert!(app.frame(SECOND_NS).is_none());

    // The same semantics again is no change.
    app.update(|| label.set("Wi-Fi"));
    assert!(!app.take_a11y_dirty());
    app.update(|| label.set("Wireless"));
    assert_eq!(
        app.semantics_of(root).expect("alive").label.as_deref(),
        Some("Wireless")
    );
    assert!(app.take_a11y_dirty());
}

#[test]
fn a_later_semantics_binding_replaces_the_earlier_one() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || sized(100.0, 100.0));
            // A widget's binding that reads its content, then the caller's that hides it.
            let words = signal("one");
            cx.bind_semantics(root, move || Semantics {
                role: Role::Heading,
                label: Some(words.get().to_owned()),
                ..Semantics::default()
            });
            cx.bind_semantics(root, || Semantics {
                hidden: true,
                ..Semantics::default()
            });
            o.set(Some((root, words)));
            root
        }
    });
    let (root, words) = out.get().expect("built");
    first_frame(&mut app);
    let hidden = Semantics {
        hidden: true,
        ..Semantics::default()
    };
    assert_eq!(app.semantics_of(root), Some(hidden.clone()));
    // The first binding never runs again: what it read changing changes nothing.
    app.take_a11y_dirty();
    app.update(|| words.set("two"));
    assert_eq!(app.semantics_of(root), Some(hidden));
    assert!(!app.take_a11y_dirty());
}

#[test]
fn tree_changes_mark_dirty() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || sized(300.0, 300.0));
            let shown = signal(true);
            let words = signal("one");
            let fill = signal(INK);
            let clip = signal(false);
            cx.bind_visual(root, move || Visual {
                background: Some(fill.get()),
                clip: clip.get(),
                ..Visual::default()
            });
            let list = cx.element();
            cx.bind_children(list, move |cx| {
                if shown.get() {
                    vec![cx.text(move || words.get().to_owned(), style)]
                } else {
                    Vec::new()
                }
            });
            let plain = cx.element();
            let field = cx.text(String::new, style);
            let buffer = signal(EditBuffer::new("x"));
            let editable = cx.editable(field, buffer, || false, || false, colors);
            cx.set_children(root, &[list, plain, field]);
            o.set(Some((
                shown, words, fill, clip, plain, field, editable, buffer,
            )));
            root
        }
    });
    let (shown, words, fill, clip, plain, field, editable, buffer) = out.get().expect("built");
    first_frame(&mut app);
    app.take_a11y_dirty();

    app.update(|| words.set("two"));
    assert!(app.take_a11y_dirty(), "a text change");
    // A colour is a repaint a service cannot see; a clip can change what is painted.
    app.update(|| fill.set(Rgba(1, 2, 3, 255)));
    assert!(!app.take_a11y_dirty(), "a background colour");
    app.update(|| clip.set(true));
    assert!(app.take_a11y_dirty(), "a clip");
    app.update(|| shown.set(false));
    assert!(app.take_a11y_dirty(), "children removed");
    app.update(|| shown.set(true));
    assert!(app.take_a11y_dirty(), "children added");
    app.set_viewport(500, 400, 1.0);
    assert!(app.take_a11y_dirty(), "a resize");
    // Handlers added later, outside any build: no layout or paint change comes with them.
    app.with_cx(|cx| cx.on_tap(plain, || {}));
    assert!(app.take_a11y_dirty(), "a tap handler makes a button");
    app.with_cx(|cx| {
        cx.text_input(
            field,
            TextInputConfig {
                editable,
                buffer,
                input_config: Box::new(|| InputConfig {
                    kind: InputKind::Text,
                    action: EnterAction::Done,
                    suggestions: true,
                    capitalize: Capitalize::None,
                    read_only: false,
                    copy_allowed: true,
                }),
                on_action: None,
                on_menu: None,
            },
        );
    });
    assert!(app.take_a11y_dirty(), "a text input");
    app.update(|| ());
    assert!(!app.take_a11y_dirty());
}

#[test]
fn defaults_follow_text_and_tap() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let text = cx.text(|| "hello".into(), style);
            let tap = cx.element();
            cx.on_tap(tap, || {});
            let tap_at = cx.element();
            cx.on_tap_at(tap_at, |_, _| {});
            let press = cx.element();
            cx.on_press_change(press, |_| {});
            let long = cx.element();
            cx.on_long_press(long, || {});
            let heading = cx.text(|| "Title".into(), style);
            cx.bind_semantics(heading, || Semantics {
                role: Role::Heading,
                label: Some("Settings".into()),
                ..Semantics::default()
            });
            let field = cx.text(String::new, style);
            let buffer = signal(EditBuffer::new("hunter2"));
            cx.editable(field, buffer, || false, || false, colors);
            cx.set_children(root, &[text, tap, tap_at, press, long, heading, field]);
            let dead = dead_element(cx);
            o.set(Some([
                root, text, tap, tap_at, press, long, heading, field, dead,
            ]));
            root
        }
    });
    let [root, text, tap, tap_at, press, long, heading, field, dead] = out.get().expect("built");
    first_frame(&mut app);
    let label = |value: &str| Semantics {
        role: Role::Label,
        value: Some(value.into()),
        ..Semantics::default()
    };
    let button = Semantics {
        role: Role::Button,
        ..Semantics::default()
    };
    assert_eq!(app.semantics_of(root), Some(Semantics::default()));
    assert_eq!(app.semantics_of(root).expect("alive").role, Role::Group);
    assert_eq!(app.semantics_of(text), Some(label("hello")));
    assert_eq!(app.semantics_of(tap), Some(button.clone()));
    assert_eq!(app.semantics_of(tap_at), Some(button.clone()));
    assert_eq!(app.semantics_of(press), Some(button));
    // A long press alone is no button.
    assert_eq!(app.semantics_of(long), Some(Semantics::default()));
    // Bound semantics replace the defaults whole.
    assert_eq!(
        app.semantics_of(heading),
        Some(Semantics {
            role: Role::Heading,
            label: Some("Settings".into()),
            ..Semantics::default()
        })
    );
    // An editor's content may be a revealed secret: no default gives it out (its text
    // input gives its value, masked as needed).
    assert_eq!(app.text_content(field).as_deref(), Some("hunter2"));
    assert_eq!(
        app.semantics_of(field),
        Some(Semantics {
            role: Role::Label,
            ..Semantics::default()
        })
    );
    // A removed element has none.
    assert_eq!(app.semantics_of(dead), None);
}

#[test]
fn accessibility_actions_are_kept_in_order() {
    let ran = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, r1, r2, r3, r4) = (
        out.clone(),
        ran.clone(),
        ran.clone(),
        ran.clone(),
        ran.clone(),
    );
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let row = cx.element();
            cx.bind_layout(row, || sized(300.0, 48.0));
            let pin = signal("Pin");
            cx.accessibility_action(row, || "Archive".into(), move || r1.set(1));
            cx.accessibility_action(row, || "Delete".into(), move || r2.set(2));
            cx.accessibility_action(row, move || pin.get().to_owned(), move || r3.set(3));
            // Refused on a removed element.
            let dead = dead_element(cx);
            cx.accessibility_action(dead, || "Gone".into(), move || r4.set(4));
            o.set(Some((row, dead, pin)));
            row
        }
    });
    let (row, dead, pin) = out.get().expect("built");
    first_frame(&mut app);
    app.take_a11y_dirty();
    assert_eq!(app.a11y_action_labels(row), ["Archive", "Delete", "Pin"]);
    assert!(app.a11y_action_labels(dead).is_empty());

    // Clicked through the accessibility tree, as a service does: the row's action buttons.
    let update = app.accessibility_tree();
    let row_id = app.a11y_node(row).expect("the row has a node");
    let buttons = update
        .nodes
        .iter()
        .find(|(id, _)| *id == row_id)
        .expect("the row is in the tree")
        .1
        .children()
        .to_vec();
    assert_eq!(buttons.len(), 3, "three actions, no more");
    // A removed element's action has no node to act on.
    assert_eq!(app.a11y_node(dead), None);
    let mut click = |id| {
        app.accessibility_action(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        })
    };
    assert!(click(buttons[1]));
    assert_eq!(ran.get(), 2);
    assert!(click(buttons[0]));
    assert_eq!(ran.get(), 1);
    assert!(click(buttons[2]));
    assert_eq!(ran.get(), 3);
    // Run again: a handler is kept after it runs.
    assert!(click(buttons[1]));
    assert_eq!(ran.get(), 2);

    // A label is a binding.
    app.update(|| pin.set("Unpin"));
    assert_eq!(app.a11y_action_labels(row), ["Archive", "Delete", "Unpin"]);
    assert!(app.take_a11y_dirty());
    assert!(app.frame(SECOND_NS).is_none(), "no relayout or repaint");
}

#[test]
fn disabled_element_offers_no_extra_actions() {
    let ran = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, r) = (out.clone(), ran.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let row = cx.element();
            cx.bind_layout(row, || sized(300.0, 48.0));
            let disabled = signal(false);
            cx.bind_semantics(row, move || Semantics {
                disabled: disabled.get(),
                ..Semantics::default()
            });
            cx.accessibility_action(row, || "Archive".into(), move || r.set(r.get() + 1));
            o.set(Some((row, disabled)));
            row
        }
    });
    let (row, disabled) = out.get().expect("built");
    first_frame(&mut app);
    let children = |app: &mut App| {
        let update = app.accessibility_tree();
        drop(accesskit_consumer::Tree::new(update.clone(), false));
        let id = app.a11y_node(row).expect("the row has a node");
        let row = &update
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .expect("built")
            .1;
        row.children().to_vec()
    };
    let action = children(&mut app)[0];
    let click = |app: &mut App| {
        app.accessibility_action(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: action,
            data: None,
        })
    };

    // Disabled after the tree was built: the action's id from that tree is refused.
    app.update(|| disabled.set(true));
    assert!(!click(&mut app));
    assert_eq!(ran.get(), 0);
    // Built again, the row has no action child, and the id stays refused.
    assert!(children(&mut app).is_empty());
    assert!(!click(&mut app));
    assert_eq!(ran.get(), 0);

    // Enabled again, it is offered and runs.
    app.update(|| disabled.set(false));
    assert_eq!(children(&mut app), [action]);
    assert!(click(&mut app));
    assert_eq!(ran.get(), 1);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "accessibility_action outside the scope that built its element")]
fn accessibility_action_outside_its_elements_scope_asserts() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let row = cx.element();
            o.set(Some(row));
            row
        }
    });
    let row = out.get().expect("built");
    app.with_cx(|cx| cx.accessibility_action(row, || "Archive".into(), || {}));
}

/// Counts its drops, and borrows the tree as it drops (through an [`Editable`] query): a
/// drop with a tree borrow held panics.
struct DropProbe {
    editable: Editable,
    drops: Rc<Cell<u32>>,
}

impl Drop for DropProbe {
    fn drop(&mut self) {
        let _ = self.editable.offset_at(0.0, 0.0);
        self.drops.set(self.drops.get() + 1);
    }
}

#[test]
fn handlers_are_replaced_like_on_tap() {
    let drops = Rc::new(Cell::new(0));
    let calls = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, d, c) = (out.clone(), drops.clone(), calls.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let text = cx.text(String::new, style);
            let buffer = signal(EditBuffer::new("x"));
            let editable = cx.editable(text, buffer, || false, || false, colors);
            cx.set_children(root, &[text]);
            let probe = || DropProbe {
                editable,
                drops: d.clone(),
            };
            let dead = dead_element(cx);

            let (p, c1) = (probe(), c.clone());
            cx.on_activate(root, move || {
                let _p = &p;
                c1.set(1);
            });
            let c2 = c.clone();
            cx.on_activate(root, move || c2.set(2));
            let p = probe();
            cx.on_activate(dead, move || {
                let _p = &p;
            });

            let (p, c3) = (probe(), c.clone());
            cx.on_scroll_page(root, move |_| {
                let _p = &p;
                c3.set(3);
                false
            });
            let c4 = c.clone();
            cx.on_scroll_page(root, move |step| {
                c4.set(4);
                step == ScrollStep::Forward
            });
            let p = probe();
            cx.on_scroll_page(dead, move |_| {
                let _p = &p;
                true
            });

            let p = probe();
            cx.accessibility_action(
                dead,
                || "Gone".into(),
                move || {
                    let _p = &p;
                },
            );
            o.set(Some((root, dead)));
            root
        }
    });
    let (root, dead) = out.get().expect("built");
    // Two replaced handlers and three refused ones went, each with no tree borrow held.
    assert_eq!(drops.get(), 5);
    first_frame(&mut app);

    assert!(app.activate(root));
    assert_eq!(calls.get(), 2);
    assert_eq!(app.scroll_page(root, ScrollStep::Forward), Some(true));
    assert_eq!(calls.get(), 4);
    assert_eq!(app.scroll_page(root, ScrollStep::Back), Some(false));
    assert!(!app.activate(dead));
    assert_eq!(app.scroll_page(dead, ScrollStep::Forward), None);
    assert_eq!(drops.get(), 5);
}

#[test]
fn changes_say_how_soon_services_must_hear() {
    use crate::AccessibilityChange::{None as Nothing, Routine, Urgent};
    use crate::semantics::LiveRegion;

    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || sized(300.0, 300.0));
            let words = signal("one");
            let plain = cx.element();
            cx.bind_layout(plain, || sized(100.0, 20.0));
            cx.bind_semantics(plain, move || Semantics {
                label: Some(words.get().to_owned()),
                ..Semantics::default()
            });
            let status = signal("Saved");
            let live = cx.element();
            cx.bind_layout(live, || sized(100.0, 20.0));
            cx.bind_semantics(live, move || Semantics {
                label: Some(status.get().to_owned()),
                live: LiveRegion::Polite,
                ..Semantics::default()
            });
            let field = cx.text(String::new, style);
            let buffer = signal(EditBuffer::new("x"));
            let editable = cx.editable(field, buffer, || false, || false, colors);
            cx.text_input(
                field,
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(|| InputConfig {
                        kind: InputKind::Text,
                        action: EnterAction::Done,
                        suggestions: true,
                        capitalize: Capitalize::None,
                        read_only: false,
                        copy_allowed: true,
                    }),
                    on_action: None,
                    on_menu: None,
                },
            );
            let tapped = cx.element();
            cx.bind_layout(tapped, || sized(100.0, 20.0));
            let taps = signal(0);
            cx.on_tap(tapped, move || taps.update(|n| *n += 1));
            let width = signal(300.0);
            cx.bind_layout(root, move || sized(width.get(), 300.0));
            cx.set_children(root, &[plain, live, field, tapped]);
            let env = cx.env();
            o.set(Some((words, status, buffer, width, field, tapped, env)));
            root
        }
    });
    let (words, status, buffer, width, field, tapped, env) = out.get().expect("built");
    first_frame(&mut app);
    assert!(app.take_accessibility_change());
    assert_eq!(app.accessibility_urgency(), Nothing);

    // A label, or a layout once painted: these may wait for the platform's interval.
    app.update(|| words.set("two"));
    assert_eq!(app.accessibility_urgency(), Routine);
    assert!(app.take_accessibility_change());
    assert_eq!(app.accessibility_urgency(), Nothing, "taken");
    app.update(|| width.set(280.0));
    assert_eq!(app.accessibility_urgency(), Nothing, "not painted yet");
    assert!(app.frame(SECOND_NS).is_some());
    assert_eq!(app.accessibility_urgency(), Routine);
    assert!(app.take_accessibility_change());

    // These never wait: a live region (an announcement), the focus, a text input's text,
    // an editor's selection, and what an accessibility action did.
    app.update(|| status.set("Saving…"));
    assert_eq!(app.accessibility_urgency(), Urgent, "a live region");
    assert!(app.take_accessibility_change());
    app.update(|| env.focus.set(Some(field)));
    assert_eq!(app.accessibility_urgency(), Urgent, "the focus");
    assert!(app.take_accessibility_change());
    drop(app.frame(2 * SECOND_NS));
    app.take_accessibility_change();
    app.update(|| buffer.update(|b| b.insert("y")));
    drop(app.frame(3 * SECOND_NS));
    assert_eq!(app.accessibility_urgency(), Urgent, "the text");
    assert!(app.take_accessibility_change());
    app.update(|| buffer.update(|b| b.select(0, 1)));
    drop(app.frame(4 * SECOND_NS));
    assert_eq!(app.accessibility_urgency(), Urgent, "the selection");
    assert!(app.take_accessibility_change());
    app.accessibility_tree();
    let node = app.a11y_node(tapped).expect("the button has a node");
    assert!(app.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }));
    app.update(|| words.set("three"));
    assert_eq!(app.accessibility_urgency(), Urgent, "an action's result");
    assert!(app.take_accessibility_change());
    // Taking the change takes its urgency too.
    app.update(|| words.set("four"));
    assert_eq!(app.accessibility_urgency(), Routine);
}

#[test]
fn debug_shows_the_lengths_of_its_texts_only() {
    let semantics = Semantics {
        label: Some("Email".to_owned()),
        value: Some("ana@site".to_owned()),
        error: Some("Enter an email address".to_owned()),
        ..Semantics::default()
    };
    let debug = format!("{semantics:?}");
    for text in ["Email", "ana@site", "Enter an email address"] {
        assert!(!debug.contains(text), "{text:?} shows");
    }
    for len in [
        "label_len: Some(5)",
        "value_len: Some(8)",
        "error_len: Some(22)",
    ] {
        assert!(debug.contains(len), "{len} is missing: {debug}");
    }
    // The other fields print as a derive prints them.
    for field in [
        "role: Group",
        "toggled: None",
        "live: Off",
        "focus_ring: true",
    ] {
        assert!(debug.contains(field), "{field} is missing: {debug}");
    }
}

#[test]
fn debug_prints_mixed_and_the_range_numbers() {
    let semantics = Semantics {
        mixed: true,
        range: Some(RangeValue::new(0.25, 0.0, 1.0).with_step(0.5)),
        ..Semantics::default()
    };
    let debug = format!("{semantics:?}");
    // A range's numbers are no user text: they print as a derive prints them.
    for field in [
        "mixed: true",
        "range: Some(RangeValue { value: 0.25, min: 0.0, max: 1.0, step: Some(0.5) })",
    ] {
        assert!(debug.contains(field), "{field} is missing: {debug}");
    }
    let plain = format!("{:?}", Semantics::default());
    assert!(
        plain.contains("mixed: false") && plain.contains("range: None"),
        "{plain}"
    );
}
