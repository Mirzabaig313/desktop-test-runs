//! What of the AppKit side runs off the main thread, on the Mac host: what a node is to AppKit (its
//! role, its value, its actions) on hand-built trees, the names against AppKit's own constants, and
//! the classes' registration against AppKit's own method signatures.
//!
//! A harness test runs on a thread of its own, so no element is made here. What a made element
//! answers is the `mac_elements` test's, on the main thread and on the gallery's real trees.

use accesskit::{Action, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate};
use accesskit_consumer::{NodeRef, Tree};
use framebind_core::EXTRA_ACTION_CLASS;
use objc2::runtime::AnyClass;
use objc2::{ClassType, sel};
use objc2_foundation::NSString;

use super::actions::CustomAction;
use super::describe::{
    Kind, Value, is_chosen, kind, label, page_action, page_names, value, value_description,
};
use super::element::{Element, ElementIvars};
use super::notify;
use super::system::{NSAccessibilityCustomAction, NSAccessibilityElement};

const A: NodeId = NodeId(1);
const INNER: NodeId = NodeId(2);

/// Runs `read` on a node of `role` that `set` fills, alone in a window.
fn on<T>(role: Role, set: impl FnOnce(&mut Node), read: impl FnOnce(&NodeRef) -> T) -> T {
    holding(role, set, None, read)
}

/// [`on`], with `inner` as the node's one child.
fn holding<T>(
    role: Role,
    set: impl FnOnce(&mut Node),
    inner: Option<Node>,
    read: impl FnOnce(&NodeRef) -> T,
) -> T {
    let mut window = Node::new(Role::Window);
    window.set_bounds(Rect::new(0.0, 0.0, 200.0, 200.0));
    window.set_children(vec![A]);
    let mut node = Node::new(role);
    node.set_label("Name");
    node.set_bounds(Rect::new(0.0, 0.0, 100.0, 40.0));
    set(&mut node);
    let mut nodes = vec![(NodeId(0), window)];
    if let Some(mut inner) = inner {
        inner.set_bounds(Rect::new(0.0, 0.0, 50.0, 40.0));
        node.set_children(vec![INNER]);
        nodes.push((INNER, inner));
    }
    nodes.push((A, node));
    let tree = Tree::new(
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(0),
        },
        true,
    );
    let node = tree
        .state()
        .node_by_tree_local_id(A, TreeId::ROOT)
        .expect("the node is in the tree");
    read(&node)
}

fn plain(role: Role) -> Kind {
    on(role, |_| {}, kind)
}

#[test]
fn roles_map_to_appkits() {
    let cases = [
        (Role::Label, "AXStaticText", None),
        (Role::Heading, "AXHeading", None),
        (Role::Button, "AXButton", None),
        (Role::Link, "AXLink", None),
        (Role::Image, "AXImage", None),
        (Role::Switch, "AXCheckBox", Some("AXSwitch")),
        (Role::CheckBox, "AXCheckBox", None),
        (Role::RadioGroup, "AXRadioGroup", None),
        (Role::RadioButton, "AXRadioButton", None),
        (Role::TabList, "AXTabGroup", None),
        (Role::Tab, "AXRadioButton", Some("AXTabButton")),
        (Role::Slider, "AXSlider", None),
        (Role::SpinButton, "AXIncrementor", None),
        (Role::ProgressIndicator, "AXProgressIndicator", None),
        (Role::ScrollView, "AXScrollArea", None),
        (Role::List, "AXList", None),
        (Role::ListBox, "AXList", None),
        (Role::ListBoxOption, "AXStaticText", None),
        (Role::Menu, "AXMenu", None),
        (Role::MenuItem, "AXMenuItem", None),
        (Role::Dialog, "AXGroup", Some("AXDialog")),
        (Role::TextInput, "AXTextField", None),
        (Role::EmailInput, "AXTextField", None),
        (Role::UrlInput, "AXTextField", None),
        (Role::NumberInput, "AXTextField", None),
        (Role::SearchInput, "AXTextField", Some("AXSearchField")),
        (Role::MultilineTextInput, "AXTextArea", None),
    ];
    for (role, name, subrole) in cases {
        let found = plain(role);
        assert_eq!((found.role, found.subrole), (name, subrole), "{role:?}");
    }
}

#[test]
fn a_masked_field_is_a_secure_text_field() {
    let masked = plain(Role::PasswordInput);
    assert_eq!(masked.role, "AXTextField");
    assert_eq!(masked.subrole, Some("AXSecureTextField"));
    let one_character_repeated = |n: &mut Node| n.set_value("aaaa");
    assert_eq!(
        on(Role::PasswordInput, one_character_repeated, value),
        Some(Value::Text("\u{2022}".repeat(4))),
        "bullets, whatever the value holds"
    );
    assert_eq!(
        on(Role::TextInput, |n| n.set_value("shown"), value),
        Some(Value::Text("shown".to_owned())),
        "a shown secret is a plain field"
    );
}

#[test]
fn a_row_is_a_button_a_text_or_a_group() {
    let clicked = on(Role::ListItem, |n| n.add_action(Action::Click), kind);
    assert_eq!(clicked.role, "AXButton", "a row that opens or chooses");
    assert_eq!(plain(Role::ListItem).role, "AXStaticText", "a row to read");
    let mut inside = Node::new(Role::Button);
    inside.set_label("Open");
    inside.add_action(Action::Click);
    let held = holding(Role::ListItem, |_| {}, Some(inside), kind);
    assert_eq!(held.role, "AXGroup", "a row that holds elements");
    assert_eq!(plain(Role::Group).role, "AXStaticText", "a merged text");
}

#[test]
fn a_button_that_stays_down_is_a_toggle() {
    let chip = |n: &mut Node| {
        n.add_action(Action::Click);
        n.set_toggled(Toggled::True);
    };
    let found = on(Role::Button, chip, kind);
    assert_eq!(
        (found.role, found.subrole),
        ("AXCheckBox", Some("AXToggle"))
    );
    assert_eq!(on(Role::Button, chip, value), Some(Value::Whole(1)));
}

#[test]
fn a_text_is_its_value_and_has_no_label() {
    let words = |n: &mut Node| {
        n.clear_label();
        n.set_value("Words");
    };
    assert_eq!(on(Role::Label, words, label), None);
    assert_eq!(
        on(Role::Label, words, value),
        Some(Value::Text("Words".to_owned()))
    );
    // A merged text and a row to read have a label in the tree, and are texts here.
    assert_eq!(on(Role::ListItem, |_| {}, label), None);
    assert_eq!(
        on(Role::ListItem, |_| {}, value),
        Some(Value::Text("Name".to_owned()))
    );
    let both = |n: &mut Node| n.set_value("3");
    assert_eq!(on(Role::Group, both, label).as_deref(), Some("Name"));
    assert_eq!(
        on(Role::Group, both, value),
        Some(Value::Text("3".to_owned()))
    );
}

#[test]
fn states_and_numbers_are_numbers() {
    for (toggled, number) in [(Toggled::False, 0), (Toggled::True, 1), (Toggled::Mixed, 2)] {
        let set = |n: &mut Node| n.set_toggled(toggled);
        assert_eq!(on(Role::CheckBox, set, value), Some(Value::Whole(number)));
    }
    for (chosen, number) in [(false, 0), (true, 1)] {
        let tab = on(Role::Tab, |n| n.set_selected(chosen), value);
        assert_eq!(tab, Some(Value::Whole(number)), "a tab");
        let toggled = Toggled::from(chosen);
        let radio = on(Role::RadioButton, |n| n.set_toggled(toggled), value);
        assert_eq!(radio, Some(Value::Whole(number)), "a radio");
    }
    let slider = |n: &mut Node| {
        n.set_numeric_value(0.5);
        n.set_value("Half");
    };
    assert_eq!(on(Role::Slider, slider, value), Some(Value::Number(0.5)));
    assert_eq!(
        on(Role::Slider, slider, value_description).as_deref(),
        Some("Half"),
        "the text is how the number is said"
    );
    assert_eq!(on(Role::Button, |_| {}, value), None);
    assert_eq!(
        on(Role::TextInput, |n| n.set_value("x"), value_description),
        None
    );
}

#[test]
fn a_chosen_element_says_so() {
    assert_eq!(
        on(Role::ListItem, |n| n.set_selected(true), is_chosen),
        Some(true)
    );
    assert_eq!(
        on(Role::ListItem, |n| n.set_selected(false), is_chosen),
        Some(false)
    );
    assert_eq!(on(Role::ListItem, |_| {}, is_chosen), None);
}

#[test]
fn a_page_scroll_is_offered_where_there_is_room() {
    let down = |n: &mut Node| {
        n.add_action(Action::ScrollDown);
        n.add_action(Action::Focus);
    };
    assert_eq!(
        on(Role::ScrollView, down, page_names),
        ["AXScrollDownByPage"]
    );
    assert_eq!(on(Role::ScrollView, |_| {}, page_names), [""; 0]);
    for (name, action) in [
        ("AXScrollDownByPage", Action::ScrollDown),
        ("AXScrollUpByPage", Action::ScrollUp),
        ("AXScrollLeftByPage", Action::ScrollLeft),
        ("AXScrollRightByPage", Action::ScrollRight),
    ] {
        assert_eq!(page_action(name), Some(action));
    }
    for other in ["AXPress", "", "AXScrollDownByPage ", "axscrolldownbypage"] {
        assert_eq!(page_action(other), None, "{other:?}");
    }
}

#[test]
fn an_extra_action_is_no_kind_of_its_own() {
    let extra = |n: &mut Node| {
        n.add_action(Action::Click);
        n.set_class_name(EXTRA_ACTION_CLASS);
    };
    assert_eq!(on(Role::Button, extra, kind).role, "AXButton");
}

/// AppKit's own constants, for the names the code writes out.
fn appkit_names() -> Vec<(&'static NSString, &'static str)> {
    macro_rules! names {
        ($($constant:ident => $name:expr),* $(,)?) => {{
            #[link(name = "AppKit", kind = "framework")]
            unsafe extern "C" {
                $(static $constant: &'static NSString;)*
            }
            // SAFETY: each is an `NSString * const` global of AppKit (`NSAccessibilityConstants.h`)
            // that macOS 14 defines, never changed and alive for the process.
            unsafe { vec![$(($constant, $name)),*] }
        }};
    }
    names! {
        NSAccessibilityStaticTextRole => "AXStaticText",
        NSAccessibilityButtonRole => "AXButton",
        NSAccessibilityLinkRole => "AXLink",
        NSAccessibilityImageRole => "AXImage",
        NSAccessibilityCheckBoxRole => "AXCheckBox",
        NSAccessibilityRadioGroupRole => "AXRadioGroup",
        NSAccessibilityRadioButtonRole => "AXRadioButton",
        NSAccessibilityTabGroupRole => "AXTabGroup",
        NSAccessibilitySliderRole => "AXSlider",
        NSAccessibilityIncrementorRole => "AXIncrementor",
        NSAccessibilityProgressIndicatorRole => "AXProgressIndicator",
        NSAccessibilityScrollAreaRole => "AXScrollArea",
        NSAccessibilityListRole => "AXList",
        NSAccessibilityMenuRole => "AXMenu",
        NSAccessibilityMenuItemRole => "AXMenuItem",
        NSAccessibilityGroupRole => "AXGroup",
        NSAccessibilityTextFieldRole => "AXTextField",
        NSAccessibilityTextAreaRole => "AXTextArea",
        NSAccessibilitySwitchSubrole => "AXSwitch",
        NSAccessibilityToggleSubrole => "AXToggle",
        NSAccessibilityTabButtonSubrole => "AXTabButton",
        NSAccessibilityDialogSubrole => "AXDialog",
        NSAccessibilitySearchFieldSubrole => "AXSearchField",
        NSAccessibilitySecureTextFieldSubrole => "AXSecureTextField",
        NSAccessibilityLayoutChangedNotification => notify::LAYOUT_CHANGED,
        NSAccessibilityFocusedUIElementChangedNotification => notify::FOCUS_CHANGED,
        NSAccessibilityValueChangedNotification => notify::VALUE_CHANGED,
        NSAccessibilityUIElementDestroyedNotification => notify::DESTROYED,
        NSAccessibilityAnnouncementRequestedNotification => notify::ANNOUNCEMENT,
        NSAccessibilityAnnouncementKey => notify::ANNOUNCEMENT_KEY,
        NSAccessibilityPriorityKey => notify::PRIORITY_KEY,
    }
}

#[test]
fn every_name_is_appkits_constant() {
    for (constant, name) in appkit_names() {
        assert_eq!(constant.to_string(), name);
    }
}

/// Registration checks each overridden method against the superclass's signature in a debug
/// build, and panics on a mismatch.
#[test]
fn the_classes_register_with_appkits_signatures() {
    let element: &AnyClass = Element::class();
    assert_eq!(element.superclass(), Some(NSAccessibilityElement::class()));
    let own: Vec<_> = element
        .instance_methods()
        .iter()
        .map(|m| m.name())
        .collect();
    for selector in [
        sel!(accessibilityParent),
        sel!(accessibilityWindow),
        sel!(accessibilityTopLevelUIElement),
        sel!(isAccessibilityElement),
        sel!(accessibilityRole),
        sel!(accessibilitySubrole),
        sel!(accessibilityRoleDescription),
        sel!(accessibilityLabel),
        sel!(accessibilityValue),
        sel!(accessibilityValueDescription),
        sel!(accessibilityMinValue),
        sel!(accessibilityMaxValue),
        sel!(accessibilityHelp),
        sel!(accessibilityFrame),
        sel!(accessibilityChildren),
        sel!(accessibilityCustomActions),
        sel!(isAccessibilityEnabled),
        sel!(isAccessibilitySelected),
        sel!(isAccessibilityModal),
        sel!(isAccessibilityFocused),
        sel!(setAccessibilityFocused:),
        sel!(accessibilityPerformPress),
        sel!(accessibilityPerformIncrement),
        sel!(accessibilityPerformDecrement),
        sel!(accessibilityActionNames),
        sel!(accessibilityPerformAction:),
        sel!(isAccessibilitySelectorAllowed:),
        sel!(accessibilityNotifiesWhenDestroyed),
        sel!(performCustomAction:),
    ] {
        assert!(own.contains(&selector), "the element defines {selector:?}");
    }
    assert!(
        !own.contains(&sel!(setAccessibilityValue:)),
        "no process can write a value"
    );
    assert!(
        std::mem::needs_drop::<Element>(),
        "the element's Drop releases its lookup"
    );
    assert!(!std::mem::needs_drop::<ElementIvars>(), "as `Lookup` needs");
    let action: &AnyClass = CustomAction::class();
    assert_eq!(
        action.superclass(),
        Some(NSAccessibilityCustomAction::class())
    );
}
