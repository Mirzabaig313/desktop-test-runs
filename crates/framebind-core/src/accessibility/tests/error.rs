//! [`Semantics::error`] in the tree, read through a consumer tree as an adapter does.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Invalid, TreeUpdate};
use framebind_text::EditBuffer;

use super::{
    Consumer, SECOND_NS, colors, config, find, node_of, painter, secret, sized, strings, style,
    tree_of, wide,
};
use crate::{App, BuildCx, ElementId, InputKind, Role, Semantics, Signal, TextInputConfig, signal};

const LABEL: &str = "Email";
const MESSAGE: &str = "Enter an email address";

/// An element with a label and an error: a button, or a text input when `input` is given.
struct Errored {
    app: App,
    e: ElementId,
    error: Signal<Option<&'static str>>,
}

/// A hidden secret is masked, as the field widget does.
type Input = (EditBuffer, InputKind);

fn errored(input: Option<Input>, error: Option<&'static str>) -> Errored {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let error = signal(error);
            let e = match input {
                Some((text, kind)) => text_input(cx, text, kind),
                None => {
                    let e = cx.element();
                    cx.bind_layout(e, || sized(100.0, 48.0));
                    e
                }
            };
            cx.bind_semantics(e, move || Semantics {
                role: Role::Button,
                label: Some(LABEL.to_owned()),
                error: error.get().map(str::to_owned),
                ..Semantics::default()
            });
            cx.set_children(root, &[e]);
            o.set(Some((e, error)));
            root
        }
    });
    let (e, error) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    Errored { app, e, error }
}

fn text_input(cx: &mut BuildCx, text: EditBuffer, kind: InputKind) -> ElementId {
    let e = cx.text(String::new, style);
    cx.bind_layout(e, || wide(200.0));
    let buffer = signal(text);
    let masked = move || kind == InputKind::Secret { revealed: false };
    let editable = cx.editable(e, buffer, masked, || false, colors);
    cx.text_input(
        e,
        TextInputConfig::new(editable, buffer, move || config(kind)),
    );
    e
}

/// What a consumer reads from a node.
#[derive(Debug, PartialEq)]
struct Read {
    description: Option<String>,
    invalid: Option<Invalid>,
    label: Option<String>,
    placeholder: Option<String>,
    value: Option<String>,
}

fn read(app: &App, update: &TreeUpdate, e: ElementId) -> Read {
    let id = node_of(app, update, e).0;
    let tree = accesskit_consumer::Tree::new(update.clone(), false);
    let n = find(tree.state().root(), id).expect("in the consumer's tree");
    let data = n.data();
    Read {
        description: n.description(),
        invalid: data.invalid(),
        label: data.label().map(str::to_owned),
        placeholder: data.placeholder().map(str::to_owned),
        value: data.value().map(str::to_owned),
    }
}

fn read_now(f: &mut Errored) -> Read {
    let update = tree_of(&mut f.app);
    read(&f.app, &update, f.e)
}

#[test]
fn an_error_is_the_description_and_marks_the_node_invalid() {
    let mut button = errored(None, Some(MESSAGE));
    assert_eq!(
        read_now(&mut button),
        Read {
            description: Some(MESSAGE.to_owned()),
            invalid: Some(Invalid::True),
            label: Some(LABEL.to_owned()),
            placeholder: None,
            value: None,
        }
    );

    let typed = || Some((EditBuffer::new("ana@"), InputKind::Email));
    let mut input = errored(typed(), Some(MESSAGE));
    let mut plain = errored(typed(), None);
    let (with, without) = (read_now(&mut input), read_now(&mut plain));
    assert_eq!(with.description.as_deref(), Some(MESSAGE));
    assert_eq!(with.invalid, Some(Invalid::True));
    assert_eq!(with.label.as_deref(), Some(LABEL));
    assert_eq!(with.placeholder.as_deref(), Some(LABEL));
    assert_eq!(with.value.as_deref(), Some("ana@"));
    assert_eq!(
        (with.label, with.placeholder, with.value),
        (without.label, without.placeholder, without.value),
        "the same as without the error"
    );
}

#[test]
fn no_error_leaves_no_description_and_no_invalid_state() {
    for input in [None, Some((EditBuffer::new("ana@"), InputKind::Email))] {
        let mut f = errored(input, None);
        let read = read_now(&mut f);
        assert_eq!((read.description, read.invalid), (None, None));
        assert_eq!(read.label.as_deref(), Some(LABEL));
    }
}

#[test]
fn clearing_the_error_clears_both() {
    let mut f = errored(Some((EditBuffer::new("ana@"), InputKind::Email)), None);
    let mut consumer = Consumer::default();
    consumer.take(&mut f.app);
    assert!(f.app.take_accessibility_change(), "the first tree");

    f.app.update(|| f.error.set(Some(MESSAGE)));
    assert!(f.app.take_accessibility_change());
    assert!(!f.app.take_accessibility_change());
    let update = consumer.take(&mut f.app);
    let set = read(&f.app, &update, f.e);
    assert_eq!(set.description.as_deref(), Some(MESSAGE));
    assert_eq!(set.invalid, Some(Invalid::True));

    f.app.update(|| f.error.set(None));
    assert!(f.app.take_accessibility_change());
    assert!(!f.app.take_accessibility_change());
    let update = consumer.take(&mut f.app);
    let cleared = read(&f.app, &update, f.e);
    assert_eq!((cleared.description, cleared.invalid), (None, None));
    assert_eq!(cleared.value.as_deref(), Some("ana@"));
}

#[test]
fn an_unchanged_error_does_no_work() {
    let mut f = errored(
        Some((EditBuffer::new("ana@"), InputKind::Email)),
        Some(MESSAGE),
    );
    assert!(f.app.take_accessibility_change(), "the first tree");
    let mut now = SECOND_NS;
    assert!(f.app.frame(now).is_none(), "no frame at rest");
    assert!(!f.app.take_accessibility_change());

    f.app.update(|| f.error.set(Some(MESSAGE)));
    assert!(!f.app.take_accessibility_change(), "the same message");
    now += SECOND_NS;
    assert!(f.app.frame(now).is_none());

    let nodes = f.app.live_reactive_nodes();
    let (measures, layouts) = (f.app.measure_calls(), f.app.layout_passes());
    for _ in 0..10 {
        now += SECOND_NS;
        f.app.repaint_all();
        let drawn = f.app.frame(now).expect("invalidated");
        assert!(!drawn.wants_next);
        f.app.recycle_scene(drawn.scene);
        assert!(!f.app.take_accessibility_change(), "a repaint is no change");
    }
    assert_eq!(f.app.live_reactive_nodes(), nodes, "no reactive node made");
    assert_eq!(f.app.measure_calls(), measures, "nothing measured again");
    assert_eq!(f.app.layout_passes(), layouts, "nothing laid out again");
    assert!(f.app.frame(now + SECOND_NS).is_none(), "no frame at rest");
}

#[test]
fn an_error_on_a_masked_secret_never_holds_its_text() {
    let hidden = InputKind::Secret { revealed: false };
    let mut f = errored(Some((secret("hunter2"), hidden)), Some(MESSAGE));
    let update = tree_of(&mut f.app);
    let read = read(&f.app, &update, f.e);
    assert_eq!(
        read.description.as_deref(),
        Some(MESSAGE),
        "the message only"
    );
    assert_eq!(read.invalid, Some(Invalid::True));
    assert_eq!(read.value.as_deref(), Some("•••••••"));
    for s in strings(&update) {
        assert!(!s.contains("hunter"), "{s:?}");
    }
    assert!(!format!("{update:?}").contains("hunter"));
}
