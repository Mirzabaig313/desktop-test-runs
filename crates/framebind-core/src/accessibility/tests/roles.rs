//! The roles of standard controls and their states in the tree: each [`Role`] of a choice,
//! a slider, a tab, a menu or a list box maps to its AccessKit role, a checkbox can be
//! [mixed](crate::Semantics::mixed), and a [range](crate::Semantics::range) gives the node its
//! numeric value, ends and step, or nothing when it makes no sense.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Node, Orientation, Role as AkRole, Toggled};

use super::{Consumer, find, node_of, painter, sized};
use crate::{App, BuildCx, ElementId, RangeValue, Role, Semantics};

/// The node of one element bound to `semantics`, from a tree a consumer accepts.
fn node_with(semantics: Semantics) -> Node {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || sized(40.0, 20.0));
            let semantics = semantics.clone();
            cx.bind_semantics(e, move || semantics.clone());
            o.set(Some(e));
            e
        }
    });
    let e: ElementId = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = Consumer::default().take(&mut app);
    node_of(&app, &update, e).1.clone()
}

fn slider(range: RangeValue) -> Node {
    node_with(Semantics {
        role: Role::Slider,
        range: Some(range),
        ..Semantics::default()
    })
}

/// Whether `node` carries none of a range's numbers.
fn has_no_range(node: &Node) -> bool {
    node.numeric_value().is_none()
        && node.min_numeric_value().is_none()
        && node.max_numeric_value().is_none()
        && node.numeric_value_step().is_none()
}

const NEW_ROLES: [(Role, AkRole); 10] = [
    (Role::Checkbox, AkRole::CheckBox),
    (Role::RadioGroup, AkRole::RadioGroup),
    (Role::Radio, AkRole::RadioButton),
    (Role::Slider, AkRole::Slider),
    (Role::TabList, AkRole::TabList),
    (Role::Tab, AkRole::Tab),
    (Role::Menu, AkRole::Menu),
    (Role::MenuItem, AkRole::MenuItem),
    (Role::ListBox, AkRole::ListBox),
    (Role::ListBoxOption, AkRole::ListBoxOption),
];

#[test]
fn each_new_role_maps_to_its_accesskit_role() {
    for (role, expected) in NEW_ROLES {
        let node = node_with(Semantics {
            role,
            label: Some("Name".into()),
            ..Semantics::default()
        });
        assert_eq!(node.role(), expected, "{role:?}");
    }
}

#[test]
fn a_mixed_checkbox_is_toggled_mixed() {
    for toggled in [false, true] {
        let node = node_with(Semantics {
            role: Role::Checkbox,
            toggled: Some(toggled),
            mixed: true,
            ..Semantics::default()
        });
        assert_eq!(node.toggled(), Some(Toggled::Mixed), "toggled {toggled}");
    }
    // Not mixed: on and off as before.
    let node = node_with(Semantics {
        role: Role::Checkbox,
        toggled: Some(true),
        ..Semantics::default()
    });
    assert_eq!(node.toggled(), Some(Toggled::True));
}

#[test]
fn mixed_without_toggled_sets_nothing() {
    let node = node_with(Semantics {
        role: Role::Checkbox,
        mixed: true,
        ..Semantics::default()
    });
    assert_eq!(node.toggled(), None);
}

#[test]
fn range_reaches_the_node_with_its_step() {
    let node = slider(RangeValue::new(0.4, 0.0, 2.0).with_step(0.1));
    assert_eq!(node.numeric_value(), Some(f64::from(0.4_f32)));
    assert_eq!(node.min_numeric_value(), Some(0.0));
    assert_eq!(node.max_numeric_value(), Some(2.0));
    assert_eq!(node.numeric_value_step(), Some(f64::from(0.1_f32)));
}

#[test]
fn a_range_without_step_has_no_step() {
    let node = slider(RangeValue::new(3.0, 1.0, 5.0));
    assert_eq!(node.numeric_value(), Some(3.0));
    assert_eq!(node.min_numeric_value(), Some(1.0));
    assert_eq!(node.max_numeric_value(), Some(5.0));
    assert_eq!(node.numeric_value_step(), None);
}

#[test]
fn a_bad_step_is_left_off() {
    for step in [0.0, -0.1, f32::NAN, f32::INFINITY] {
        let node = slider(RangeValue::new(0.5, 0.0, 1.0).with_step(step));
        assert_eq!(node.numeric_value_step(), None, "step {step}");
        // The rest of the range stays.
        assert_eq!(node.numeric_value(), Some(0.5), "step {step}");
    }
}

#[test]
fn a_value_past_the_range_is_clamped() {
    assert_eq!(
        slider(RangeValue::new(7.0, 0.0, 5.0)).numeric_value(),
        Some(5.0)
    );
    assert_eq!(
        slider(RangeValue::new(-1.0, 0.0, 5.0)).numeric_value(),
        Some(0.0)
    );
}

#[test]
fn a_non_finite_range_sets_no_numbers() {
    // Each of these has its min below its max: only the finiteness check refuses them.
    for range in [
        RangeValue::new(f32::NAN, 0.0, 1.0),
        RangeValue::new(f32::INFINITY, 0.0, 1.0),
        RangeValue::new(0.5, f32::NEG_INFINITY, 1.0),
        RangeValue::new(0.5, 0.0, f32::INFINITY),
    ] {
        let node = slider(range.with_step(0.1));
        assert_eq!(node.role(), AkRole::Slider, "{range:?}: the node stays");
        assert!(has_no_range(&node), "{range:?}");
    }
}

#[test]
fn an_inverted_range_stays_out_of_the_tree() {
    for range in [
        RangeValue::new(0.5, 1.0, 0.0),
        RangeValue::new(1.0, 1.0, 1.0),
        RangeValue::new(0.5, f32::NAN, 1.0),
    ] {
        let node = slider(range.with_step(0.1));
        assert!(has_no_range(&node), "{range:?}");
    }
}

#[test]
fn a_tab_list_is_horizontal() {
    let node = node_with(Semantics {
        role: Role::TabList,
        set_size: Some(3),
        ..Semantics::default()
    });
    assert_eq!(node.orientation(), Some(Orientation::Horizontal));
    // Other sets keep no orientation (vertical to an adapter).
    for role in [Role::List, Role::RadioGroup, Role::ListBox, Role::Menu] {
        assert_eq!(
            node_with(Semantics {
                role,
                ..Semantics::default()
            })
            .orientation(),
            None
        );
    }
}

#[test]
fn new_roles_check_in_the_consumer() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let set = |cx: &mut BuildCx, role: Role, item: Role, size: usize| {
                let parent = cx.element();
                cx.bind_semantics(parent, move || Semantics {
                    role,
                    set_size: Some(size),
                    ..Semantics::default()
                });
                let items: Vec<ElementId> = (0..size)
                    .map(|i| {
                        let e = cx.element();
                        cx.bind_layout(e, || sized(40.0, 20.0));
                        cx.on_tap(e, || {});
                        cx.bind_semantics(e, move || Semantics {
                            role: item,
                            label: Some("Item".into()),
                            toggled: (item == Role::Radio).then_some(i == 1),
                            selected: (item != Role::Radio && item != Role::MenuItem)
                                .then_some(i == 0),
                            position: Some(i),
                            ..Semantics::default()
                        });
                        e
                    })
                    .collect();
                cx.set_children(parent, &items);
                parent
            };
            let tabs = set(cx, Role::TabList, Role::Tab, 3);
            let radios = set(cx, Role::RadioGroup, Role::Radio, 2);
            let menu = set(cx, Role::Menu, Role::MenuItem, 2);
            let options = set(cx, Role::ListBox, Role::ListBoxOption, 2);
            let check = cx.element();
            cx.bind_layout(check, || sized(20.0, 20.0));
            cx.bind_semantics(check, || Semantics {
                role: Role::Checkbox,
                label: Some("Select all".into()),
                toggled: Some(false),
                mixed: true,
                ..Semantics::default()
            });
            let slider = cx.element();
            cx.bind_layout(slider, || sized(200.0, 20.0));
            cx.bind_semantics(slider, || Semantics {
                role: Role::Slider,
                label: Some("Volume".into()),
                value: Some("40%".into()),
                range: Some(RangeValue::new(0.4, 0.0, 1.0).with_step(0.05)),
                ..Semantics::default()
            });
            cx.set_children(root, &[tabs, radios, menu, options, check, slider]);
            o.set(Some((tabs, check, slider)));
            root
        }
    });
    let (tabs, check, slider) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = Consumer::default().take(&mut app);
    let tree = accesskit_consumer::Tree::new(update.clone(), false);
    let state = tree.state();
    let read = |e: ElementId| {
        let id = node_of(&app, &update, e).0;
        find(state.root(), id).expect("in the consumer's tree")
    };

    let tab_list = read(tabs);
    assert_eq!(tab_list.role(), AkRole::TabList);
    assert_eq!(tab_list.orientation(), Some(Orientation::Horizontal));
    assert_eq!(tab_list.children().count(), 3);
    assert!(tab_list.children().all(|t| t.role() == AkRole::Tab));
    assert_eq!(read(check).toggled(), Some(Toggled::Mixed));
    let s = read(slider);
    assert_eq!(s.role(), AkRole::Slider);
    assert_eq!(s.numeric_value(), Some(f64::from(0.4_f32)));
    assert_eq!(s.min_numeric_value(), Some(0.0));
    assert_eq!(s.max_numeric_value(), Some(1.0));
    assert_eq!(s.numeric_value_step(), Some(f64::from(0.05_f32)));
}
