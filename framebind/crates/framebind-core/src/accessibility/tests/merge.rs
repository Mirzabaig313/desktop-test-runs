//! Merged semantics ([`BuildCx::set_merge_semantics`]): a merged element is one node named
//! by its descendants, and only the descendants that stand on their own keep a node.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Node, Role as AkRole, TreeUpdate};
use accesskit_consumer::{FilterResult, common_filter};
use framebind_layout::LayoutStyle;
use framebind_text::{EditBuffer, TextStyle};

use super::{
    Consumer, INK, SECOND_NS, colors, config, find, has_node, node_of, painter, sized, style,
    tree_of, wide,
};
use crate::testing::AppCounts;
use crate::{
    App, BuildCx, ElementId, InputKind, LiveRegion, RangeValue, Role, Semantics, ShadowStyle,
    Signal, TextInputConfig, Visual, signal,
};

/// A card that merges what `inner` builds, painted once in a 400 × 600 dp window.
struct Card {
    app: App,
    card: ElementId,
    inner: Vec<ElementId>,
}

/// A merged card under a root, holding the elements `inner` builds; `label` binds its own label.
fn card(
    label: Option<&'static str>,
    inner: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static,
) -> Card {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let made = Rc::new(std::cell::RefCell::new(Vec::new()));
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let card = cx.element();
            if let Some(label) = label {
                cx.bind_semantics(card, move || Semantics {
                    label: Some(label.to_owned()),
                    ..Semantics::default()
                });
            }
            let children = inner(cx);
            cx.set_children(card, &children);
            cx.set_merge_semantics(card, true);
            cx.set_children(root, &[card]);
            *m.borrow_mut() = children;
            o.set(Some(card));
            root
        }
    });
    let card = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let inner = made.borrow().clone();
    Card { app, card, inner }
}

/// `sized`, and kept at that size in a parent too small for it, as a scroll view's content is.
fn unshrunk(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        shrink: 0.0,
        ..sized(w, h)
    }
}

fn text(cx: &mut BuildCx, content: &'static str) -> ElementId {
    cx.text(move || content.to_owned(), style)
}

/// A tappable box holding the text `content`.
fn button(cx: &mut BuildCx, content: &'static str) -> ElementId {
    let b = cx.element();
    cx.bind_layout(b, || sized(120.0, 40.0));
    cx.on_tap(b, || {});
    let t = text(cx, content);
    cx.set_children(b, &[t]);
    b
}

fn label_of(app: &App, update: &TreeUpdate, e: ElementId) -> Option<String> {
    node_of(app, update, e).1.label().map(str::to_owned)
}

/// Every label and value in `update`, to look for a text that must not be there.
fn all_labels(update: &TreeUpdate) -> Vec<&str> {
    update
        .nodes
        .iter()
        .filter_map(|(_, n): &(_, Node)| n.label())
        .collect()
}

#[test]
fn a_merged_card_reads_its_texts_as_one() {
    let mut c = card(None, |cx| vec![text(cx, "Title"), text(cx, "Subtitle")]);
    let update = tree_of(&mut c.app);
    let (_, card) = node_of(&c.app, &update, c.card);
    assert_eq!(card.label(), Some("Title, Subtitle"));
    assert_eq!(
        card.role(),
        AkRole::Group,
        "a node of its own, not a container services flatten"
    );
    assert!(card.children().is_empty(), "the texts are in its label");
    for e in &c.inner {
        assert!(!has_node(&c.app, &update, *e), "a merged text has no node");
    }
}

/// A tappable merged row is one button named by what it holds, as Compose's clickable row.
#[test]
fn a_tappable_merged_row_is_one_button() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let row = cx.element();
            cx.bind_layout(row, || sized(300.0, 60.0));
            cx.on_tap(row, || {});
            let title = text(cx, "Inbox");
            let count = text(cx, "3 new");
            cx.set_children(row, &[title, count]);
            cx.set_merge_semantics(row, true);
            o.set(Some(row));
            row
        }
    });
    let row = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);
    let (_, node) = node_of(&app, &update, row);
    assert_eq!(node.role(), AkRole::Button);
    assert_eq!(node.label(), Some("Inbox, 3 new"));
    assert!(node.children().is_empty());
}

#[test]
fn labels_and_label_values_join_in_reading_order() {
    let mut c = card(None, |cx| {
        let heading = cx.element();
        cx.bind_semantics(heading, || Semantics {
            role: Role::Heading,
            label: Some("Heading".into()),
            ..Semantics::default()
        });
        let named = cx.element();
        cx.bind_semantics(named, || Semantics {
            role: Role::Label,
            label: Some("Name".into()),
            value: Some("Value".into()),
            ..Semantics::default()
        });
        // A value that is not a label's text is a control's state: it does not join.
        let progress = cx.element();
        cx.bind_semantics(progress, || Semantics {
            role: Role::ProgressIndicator,
            label: Some("Progress".into()),
            value: Some("40%".into()),
            ..Semantics::default()
        });
        let row = cx.element();
        let deep = text(cx, "Deep");
        cx.set_children(row, &[deep]);
        let empty = text(cx, "");
        vec![heading, named, progress, row, empty, text(cx, "Last")]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(
        label_of(&c.app, &update, c.card).as_deref(),
        Some("Heading, Name, Value, Progress, Deep, Last"),
        "depth first, empty texts skipped"
    );
}

#[test]
fn a_merge_with_nothing_to_read_is_unnamed() {
    let mut c = card(None, |cx| {
        let b = cx.element();
        cx.bind_layout(b, || sized(10.0, 10.0));
        vec![b]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(label_of(&c.app, &update, c.card), None);
}

#[test]
fn a_bound_label_wins_over_the_merge() {
    let mut c = card(Some("Order"), |cx| {
        vec![text(cx, "Title"), text(cx, "Subtitle")]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(label_of(&c.app, &update, c.card).as_deref(), Some("Order"));
    for e in &c.inner {
        assert!(!has_node(&c.app, &update, *e), "still merged away");
    }
}

#[test]
fn a_button_inside_stays_its_own_node() {
    let mut c = card(None, |cx| vec![text(cx, "Title"), button(cx, "Delete")]);
    let update = tree_of(&mut c.app);
    let (_, card) = node_of(&c.app, &update, c.card);
    assert_eq!(card.label(), Some("Title"), "the button's text is its own");
    let (button_id, button) = node_of(&c.app, &update, c.inner[1]);
    assert_eq!(
        card.children(),
        [button_id],
        "the button hangs under the card"
    );
    assert_eq!(button.role(), AkRole::Button);
    assert_eq!(button.children().len(), 1, "its text keeps its node");
    assert!(!has_node(&c.app, &update, c.inner[0]));
}

#[test]
fn a_button_in_a_merged_row_stays_below() {
    let in_row = Rc::new(Cell::new(None));
    let r = in_row.clone();
    let mut c = card(None, move |cx| {
        let row = cx.element();
        let before = text(cx, "Before");
        let b = button(cx, "Delete");
        let after = text(cx, "After");
        cx.set_children(row, &[before, b, after]);
        r.set(Some(b));
        let second = button(cx, "Undo");
        vec![text(cx, "Title"), row, second]
    });
    let update = tree_of(&mut c.app);
    let (_, card) = node_of(&c.app, &update, c.card);
    assert_eq!(card.label(), Some("Title, Before, After"));
    let (delete, _) = node_of(&c.app, &update, in_row.get().expect("built"));
    let (undo, _) = node_of(&c.app, &update, c.inner[2]);
    assert_eq!(card.children(), [delete, undo], "paint order");
    assert!(
        !has_node(&c.app, &update, c.inner[1]),
        "the row is merged away"
    );
}

/// Each text of a mixed card is read in exactly one place: its own node or the card's name.
#[test]
fn each_text_is_read_in_one_place() {
    let mut c = card(None, |cx| {
        let row = cx.element();
        let deep = text(cx, "Deep");
        let b = button(cx, "Delete");
        cx.set_children(row, &[deep, b]);
        let nested = cx.element();
        let inner = text(cx, "Inner");
        cx.set_children(nested, &[inner]);
        cx.set_merge_semantics(nested, true);
        let live = cx.text(|| "Saving".to_owned(), style);
        cx.bind_semantics(live, || Semantics {
            role: Role::Label,
            value: Some("Saving".into()),
            live: LiveRegion::Polite,
            ..Semantics::default()
        });
        vec![text(cx, "Title"), row, nested, live]
    });
    let update = tree_of(&mut c.app);
    let read: Vec<&str> = update
        .nodes
        .iter()
        .flat_map(|(_, n)| [n.label(), n.value()])
        .flatten()
        .collect();
    for word in ["Title", "Deep", "Delete", "Inner", "Saving"] {
        let places = read.iter().filter(|r| r.contains(word)).count();
        assert_eq!(places, 1, "{word} is read in {places} places: {read:?}");
    }
}

#[test]
fn a_disabled_button_stays_its_own_node() {
    let mut c = card(None, |cx| {
        let b = button(cx, "Delete");
        cx.bind_semantics(b, || Semantics {
            role: Role::Button,
            disabled: true,
            ..Semantics::default()
        });
        vec![text(cx, "Title"), b]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(label_of(&c.app, &update, c.card).as_deref(), Some("Title"));
    assert!(
        has_node(&c.app, &update, c.inner[1]),
        "the shape does not change with the enabled state"
    );
}

/// Each element that stands on its own keeps its node under the card, and its text does not
/// join the card's label.
#[test]
fn elements_that_stand_alone_keep_their_nodes() {
    let mut c = card(None, |cx| {
        let activate = cx.element();
        cx.bind_layout(activate, || sized(40.0, 20.0));
        cx.on_activate(activate, || {});
        let adjust = cx.element();
        cx.bind_layout(adjust, || sized(40.0, 20.0));
        cx.on_adjust(adjust, |_| {});
        cx.bind_semantics(adjust, || Semantics {
            role: Role::Slider,
            range: Some(RangeValue::new(0.5, 0.0, 1.0)),
            ..Semantics::default()
        });
        let pager = cx.element();
        cx.bind_layout(pager, || sized(40.0, 20.0));
        cx.on_scroll_page(pager, |_| true);
        let action = cx.element();
        cx.bind_layout(action, || sized(40.0, 20.0));
        cx.accessibility_action(action, || "Archive".into(), || {});
        let live = cx.element();
        cx.bind_semantics(live, || Semantics {
            label: Some("Saving".into()),
            live: LiveRegion::Polite,
            ..Semantics::default()
        });
        let nested = cx.element();
        let inner_text = text(cx, "Inner");
        cx.set_children(nested, &[inner_text]);
        cx.set_merge_semantics(nested, true);
        let mut all = vec![activate, adjust, pager, action, live, nested];
        for e in all.clone() {
            let t = text(cx, "Own");
            cx.set_children(e, &[t]);
        }
        cx.set_children(nested, &[inner_text]);
        all.insert(0, text(cx, "Title"));
        all
    });
    let update = tree_of(&mut c.app);
    let (_, card) = node_of(&c.app, &update, c.card);
    assert_eq!(card.label(), Some("Title"));
    for e in &c.inner[1..] {
        let (id, _) = node_of(&c.app, &update, *e);
        assert!(card.children().contains(&id), "{e:?} hangs under the card");
    }
    assert_eq!(
        label_of(&c.app, &update, c.inner[6]).as_deref(),
        Some("Inner"),
        "a merge inside a merge is a node of its own, with its own label"
    );
    assert!(!all_labels(&update).iter().any(|l| l.contains("Own, ")));
}

#[test]
fn a_modal_inside_keeps_its_node() {
    let mut c = card(None, |cx| {
        let modal = cx.element();
        cx.bind_semantics(modal, || Semantics {
            role: Role::Dialog,
            label: Some("Dialog".into()),
            modal: true,
            ..Semantics::default()
        });
        let t = text(cx, "Inside");
        cx.set_children(modal, &[t]);
        vec![text(cx, "Title"), modal]
    });
    let update = tree_of(&mut c.app);
    let (_, modal) = node_of(&c.app, &update, c.inner[1]);
    assert!(modal.is_modal(), "the modal element is a node of its own");
    assert_eq!(modal.children().len(), 1);
}

#[test]
fn a_sensitive_text_never_joins_the_label() {
    let mut c = card(None, |cx| {
        let code = cx.text(
            || "4111 1111".to_owned(),
            || (TextStyle::new(16.0).with_sensitive(true), INK),
        );
        vec![text(cx, "Card number"), code]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(
        label_of(&c.app, &update, c.card).as_deref(),
        Some("Card number")
    );
    assert!(!all_labels(&update).iter().any(|l| l.contains("4111")));
    assert!(
        has_node(&c.app, &update, c.inner[1]),
        "it keeps the node it has unmerged, so a service still reaches it"
    );
}

/// A heading names itself with its text: a sensitive one must not reach the card that way
/// either.
#[test]
fn a_sensitive_heading_never_joins_the_label() {
    let mut c = card(None, |cx| {
        let code = cx.text(
            || "4111 1111".to_owned(),
            || (TextStyle::new(16.0).with_sensitive(true), INK),
        );
        cx.bind_semantics(code, || Semantics {
            role: Role::Heading,
            label: Some("4111 1111".into()),
            ..Semantics::default()
        });
        vec![text(cx, "Card number"), code]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(
        label_of(&c.app, &update, c.card).as_deref(),
        Some("Card number")
    );
}

#[test]
fn a_field_inside_never_joins_the_label() {
    let mut c = card(None, |cx| {
        let field = cx.text(String::new, style);
        cx.bind_layout(field, || wide(200.0));
        let buffer: Signal<EditBuffer> = signal(EditBuffer::new("typed text"));
        let editable = cx.editable(field, buffer, || false, || false, colors);
        cx.text_input(
            field,
            TextInputConfig {
                editable,
                buffer,
                input_config: Box::new(|| config(InputKind::Text)),
                on_action: None,
                on_menu: None,
            },
        );
        cx.bind_semantics(field, || Semantics {
            label: Some("Name".into()),
            ..Semantics::default()
        });
        vec![text(cx, "Title"), field]
    });
    let update = tree_of(&mut c.app);
    let (_, card) = node_of(&c.app, &update, c.card);
    assert_eq!(card.label(), Some("Title"), "neither its text nor its name");
    let (field_id, field) = node_of(&c.app, &update, c.inner[1]);
    assert_eq!(card.children(), [field_id]);
    assert_eq!(
        field.value(),
        Some("typed text"),
        "the field is its own node"
    );
}

#[test]
fn hidden_descendants_add_nothing() {
    let mut c = card(None, |cx| {
        let hidden = cx.text(|| "Hidden".to_owned(), style);
        cx.bind_semantics(hidden, || Semantics {
            role: Role::Label,
            value: Some("Hidden".into()),
            hidden: true,
            ..Semantics::default()
        });
        let faded = text(cx, "Faded");
        cx.bind_visual(faded, || Visual::default().opacity(0.0));
        let under = cx.element();
        cx.bind_semantics(under, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        let below = text(cx, "Below");
        cx.set_children(under, &[below]);
        vec![
            text(cx, "Title"),
            hidden,
            faded,
            under,
            text(cx, "Subtitle"),
        ]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(
        label_of(&c.app, &update, c.card).as_deref(),
        Some("Title, Subtitle")
    );
}

#[test]
fn a_text_change_inside_renames_the_card() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let subtitle = signal("Draft".to_owned());
            let card = cx.element();
            let title = text(cx, "Title");
            let sub = cx.text(move || subtitle.get(), style);
            cx.set_children(card, &[title, sub]);
            cx.set_merge_semantics(card, true);
            o.set(Some((card, subtitle)));
            card
        }
    });
    let (card, subtitle) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let mut consumer = Consumer::default();
    let update = consumer.take(&mut app);
    assert_eq!(
        label_of(&app, &update, card).as_deref(),
        Some("Title, Draft")
    );
    app.update(move || subtitle.set("Sent".to_owned()));
    assert!(app.frame(SECOND_NS).is_some());
    assert!(app.take_accessibility_change());
    let update = consumer.take(&mut app);
    assert_eq!(
        label_of(&app, &update, card).as_deref(),
        Some("Title, Sent")
    );
}

#[test]
fn turning_merge_off_restores_the_children() {
    let mut c = card(None, |cx| vec![text(cx, "Title"), text(cx, "Subtitle")]);
    let mut consumer = Consumer::default();
    consumer.take(&mut c.app);
    let before = AppCounts::of(&c.app);
    let card = c.card;
    c.app.with_cx(|cx| cx.set_merge_semantics(card, false));
    assert!(
        c.app.take_accessibility_change(),
        "a change a service sees, with no frame"
    );
    let update = consumer.take(&mut c.app);
    let (_, node) = node_of(&c.app, &update, card);
    assert_eq!(node.label(), None);
    assert_eq!(node.role(), AkRole::GenericContainer);
    assert_eq!(node.children().len(), 2);
    for e in &c.inner {
        assert!(has_node(&c.app, &update, *e));
    }
    let after = AppCounts::of(&c.app);
    assert_eq!(after.layout_passes, before.layout_passes, "no relayout");
    assert_eq!(after.measure_calls, before.measure_calls);

    // The same value again is no change.
    c.app.with_cx(|cx| cx.set_merge_semantics(card, false));
    assert!(!c.app.take_accessibility_change());

    c.app.with_cx(|cx| cx.set_merge_semantics(card, true));
    assert!(c.app.take_accessibility_change());
    let update = consumer.take(&mut c.app);
    assert_eq!(
        label_of(&c.app, &update, card).as_deref(),
        Some("Title, Subtitle")
    );
    for e in &c.inner {
        assert!(!has_node(&c.app, &update, *e));
    }
}

#[test]
fn the_merged_tree_checks_in_the_consumer() {
    let mut c = card(None, |cx| vec![text(cx, "Title"), button(cx, "Delete")]);
    let update = tree_of(&mut c.app);
    let (card_id, _) = node_of(&c.app, &update, c.card);
    let tree = accesskit_consumer::Tree::new(update, false);
    let card = find(tree.state().root(), card_id).expect("the card is in the consumer tree");
    assert_eq!(common_filter(&card), FilterResult::Include);
    assert_eq!(card.label().as_deref(), Some("Title"));
    assert_eq!(card.filtered_children(common_filter).count(), 1);
}

#[test]
fn a_merged_screen_builds_no_tree_at_rest() {
    let mut c = card(None, |cx| vec![text(cx, "Title"), button(cx, "Delete")]);
    // As a host does: take the change, then build the tree it reports.
    assert!(c.app.take_accessibility_change(), "the first tree");
    tree_of(&mut c.app);
    let before = AppCounts::of(&c.app);
    for n in 1..=5 {
        let now = n * SECOND_NS / 60;
        assert!(c.app.frame(now).is_none(), "frame {n}: nothing to draw");
        assert!(
            !c.app.take_accessibility_change(),
            "frame {n}: no tree to build"
        );
    }
    assert_eq!(
        AppCounts::of(&c.app),
        before,
        "nothing laid out, measured or made"
    );
}

#[test]
fn on_top_children_are_read_last() {
    let mut c = card(None, |cx| {
        let floating = text(cx, "Floating");
        cx.set_on_top(floating, true);
        vec![floating, text(cx, "Title")]
    });
    let update = tree_of(&mut c.app);
    assert_eq!(
        label_of(&c.app, &update, c.card).as_deref(),
        Some("Title, Floating")
    );
}

/// A merged card that clips its second text out of view: the text is not painted and still
/// names the card.
#[test]
fn a_scrolled_out_text_still_names_the_card() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let card = cx.element();
            cx.bind_layout(card, || sized(100.0, 40.0));
            cx.bind_visual(card, || Visual::default().clip(true));
            let title = text(cx, "Title");
            cx.bind_layout(title, || unshrunk(100.0, 40.0));
            let below = text(cx, "Below");
            cx.bind_layout(below, || unshrunk(100.0, 40.0));
            cx.set_children(card, &[title, below]);
            cx.set_merge_semantics(card, true);
            o.set(Some((card, below)));
            card
        }
    });
    let (card, below) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.hit_box(below).is_none(), "clipped out: not painted");
    let update = tree_of(&mut app);
    assert_eq!(
        label_of(&app, &update, card).as_deref(),
        Some("Title, Below")
    );
}

/// A merged card painted for its shadow alone has no node, so it merges nothing: an on-top
/// text inside it, painted outside the clip, keeps its node.
#[test]
fn a_merged_card_with_no_node_merges_nothing() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let clipper = cx.element();
            cx.bind_layout(clipper, || sized(100.0, 50.0));
            cx.bind_visual(clipper, || Visual::default().clip(true));
            let spacer = cx.element();
            cx.bind_layout(spacer, || unshrunk(100.0, 50.0));
            // Just below the clip, with a shadow that reaches into it: painted, its box
            // clipped to nothing.
            let card = cx.element();
            cx.bind_layout(card, || unshrunk(100.0, 50.0));
            cx.bind_visual(card, || {
                Visual::default().shadow(ShadowStyle {
                    dy: 2.0,
                    blur: 8.0,
                    color: INK,
                })
            });
            let floating = text(cx, "Floating");
            cx.set_on_top(floating, true);
            cx.set_children(card, &[floating]);
            cx.set_merge_semantics(card, true);
            cx.set_children(clipper, &[spacer, card]);
            o.set(Some((card, floating)));
            clipper
        }
    });
    let (card, floating) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert_eq!(app.hit_box(card).map(|(.., h)| h), Some(0.0));
    assert!(app.hit_box(floating).is_some_and(|(.., h)| h > 0.0));
    let update = tree_of(&mut app);
    assert!(!has_node(&app, &update, card));
    let (_, node) = node_of(&app, &update, floating);
    assert_eq!(
        node.value(),
        Some("Floating"),
        "placed as without the merge"
    );
}
