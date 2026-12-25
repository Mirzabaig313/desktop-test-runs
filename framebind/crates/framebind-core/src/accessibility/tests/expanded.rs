//! The expanded state of a disclosure ([`Semantics::expanded`]): the node's state, the expand
//! and collapse actions offered exactly where a click runs, and what each action does.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, Node};

use super::{Consumer, act, node_of, painter, sized};
use crate::{App, BuildCx, ElementId, Role, Semantics, signal};

/// One element bound to `expanded` and `disabled`, a button when `clickable`; its click flips
/// `expanded` and is counted.
struct Disclosure {
    app: App,
    e: ElementId,
    clicks: Rc<Cell<u32>>,
    /// The state the last click wrote.
    state: Rc<Cell<Option<bool>>>,
}

fn disclosure(start: Option<bool>, clickable: bool, disabled: bool) -> Disclosure {
    let out = Rc::new(Cell::new(None));
    let clicks = Rc::new(Cell::new(0));
    let state = Rc::new(Cell::new(start));
    let (o, count, written) = (out.clone(), clicks.clone(), state.clone());
    let mut app = App::new(painter(), move || {
        let expanded = signal(start);
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || sized(40.0, 20.0));
            cx.bind_semantics(e, move || Semantics {
                role: Role::Button,
                label: Some("Details".into()),
                expanded: expanded.get(),
                disabled,
                ..Semantics::default()
            });
            if clickable {
                let (count, written) = (count.clone(), written.clone());
                cx.on_tap(e, move || {
                    count.set(count.get() + 1);
                    expanded.update(|open| *open = open.map(|o| !o));
                    written.set(expanded.get_untracked());
                });
            }
            o.set(Some(e));
            e
        }
    });
    let e = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    Disclosure {
        app,
        e,
        clicks,
        state,
    }
}

/// The element's node in a fresh tree a consumer accepts.
fn node(d: &mut Disclosure) -> Node {
    let update = Consumer::default().take(&mut d.app);
    node_of(&d.app, &update, d.e).1.clone()
}

/// Sends `action` to the element's node of the last tree.
fn send(d: &mut Disclosure, action: Action) -> bool {
    let update = Consumer::default().take(&mut d.app);
    let id = node_of(&d.app, &update, d.e).0;
    act(&mut d.app, action, id, None)
}

/// Whether `node` offers Expand and whether it offers Collapse.
fn offers(node: &Node) -> (bool, bool) {
    (
        node.supports_action(Action::Expand),
        node.supports_action(Action::Collapse),
    )
}

#[test]
fn expanded_maps_to_the_accessibility_tree() {
    let open = node(&mut disclosure(Some(true), true, false));
    assert_eq!(open.is_expanded(), Some(true));
    assert_eq!(offers(&open), (false, true), "an open one collapses");
    let closed = node(&mut disclosure(Some(false), true, false));
    assert_eq!(closed.is_expanded(), Some(false));
    assert_eq!(offers(&closed), (true, false), "a closed one expands");
    let plain = node(&mut disclosure(None, true, false));
    assert_eq!(plain.is_expanded(), None, "it opens nothing");
    assert_eq!(offers(&plain), (false, false));
}

#[test]
fn only_a_usable_disclosure_offers_expand() {
    let disabled = node(&mut disclosure(Some(false), true, true));
    assert_eq!(disabled.is_expanded(), Some(false), "the state still reads");
    assert_eq!(
        offers(&disabled),
        (false, false),
        "a disabled one offers none"
    );
    let inert = node(&mut disclosure(Some(false), false, false));
    assert_eq!(offers(&inert), (false, false), "no click runs on it");
}

#[test]
fn expand_and_collapse_run_the_click() {
    let mut d = disclosure(Some(false), true, false);
    assert!(send(&mut d, Action::Expand));
    assert_eq!((d.clicks.get(), d.state.get()), (1, Some(true)));
    d.app.frame(16_000_000);
    assert!(send(&mut d, Action::Collapse));
    assert_eq!((d.clicks.get(), d.state.get()), (2, Some(false)));
}

#[test]
fn a_stale_or_unoffered_expand_is_refused() {
    let mut d = disclosure(Some(true), true, false);
    assert!(!send(&mut d, Action::Expand), "it is open already");
    let mut d = disclosure(Some(false), true, true);
    assert!(!send(&mut d, Action::Expand), "disabled");
    let mut d = disclosure(None, true, false);
    assert!(!send(&mut d, Action::Collapse), "it opens nothing");
    assert_eq!(d.clicks.get(), 0);
}

#[test]
fn debug_prints_the_expanded_state() {
    let open = Semantics {
        expanded: Some(true),
        ..Semantics::default()
    };
    assert!(format!("{open:?}").contains("expanded: Some(true)"));
    assert!(format!("{:?}", Semantics::default()).contains("expanded: None"));
}
