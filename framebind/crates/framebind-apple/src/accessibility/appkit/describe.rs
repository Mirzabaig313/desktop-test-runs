//! What a node is to AppKit, as plain values: its role and subrole, its label, its value, whether
//! it is the chosen one, and its page scrolls. No AppKit type is named here.
//!
//! The names are the strings of AppKit's constants (`NSAccessibilityConstants.h`), which a test
//! compares. `AXHeading` has a constant from macOS 26 only, so no code may name that one. The page
//! scrolls have none: they are the actions AppKit's own `NSScrollView` lists.

use accesskit::{Action, Role, Toggled};
use accesskit_consumer::{NodeRef, common_filter};

use crate::accessibility::mapping::{self, ElementRule, toggle_value};

/// An element's role and subrole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Kind {
    pub(super) role: &'static str,
    pub(super) subrole: Option<&'static str>,
}

/// An element's value: a text, or a number that is not read as one (a state, a slider's place).
#[derive(Clone, PartialEq)]
pub(super) enum Value {
    Text(String),
    Number(f64),
    Whole(i64),
}

/// A text as its length: it can be what a person typed.
impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Text(text) => f.debug_tuple("Text").field(&text.len()).finish(),
            Value::Number(number) => f.debug_tuple("Number").field(number).finish(),
            Value::Whole(number) => f.debug_tuple("Whole").field(number).finish(),
        }
    }
}

const fn is(role: &'static str) -> Kind {
    Kind {
        role,
        subrole: None,
    }
}

const fn with(role: &'static str, subrole: &'static str) -> Kind {
    Kind {
        role,
        subrole: Some(subrole),
    }
}

/// The role and subrole of `node`. A row or a merged group is a button when a click acts on it, a
/// text when it is only read, and a group when it holds elements. A dialog is a group with the
/// dialog's subrole: it is drawn in the window, and is no window.
pub(super) fn kind(node: &NodeRef) -> Kind {
    match node.role() {
        Role::Button | Role::DefaultButton if node.toggled().is_some() => {
            with("AXCheckBox", "AXToggle")
        }
        Role::Button | Role::DefaultButton => is("AXButton"),
        Role::Link => is("AXLink"),
        Role::Label | Role::ListBoxOption => is("AXStaticText"),
        Role::Heading => is("AXHeading"),
        Role::Image => is("AXImage"),
        Role::Switch => with("AXCheckBox", "AXSwitch"),
        Role::CheckBox => is("AXCheckBox"),
        Role::RadioGroup => is("AXRadioGroup"),
        Role::RadioButton => is("AXRadioButton"),
        Role::TabList => is("AXTabGroup"),
        Role::Tab => with("AXRadioButton", "AXTabButton"),
        Role::Slider => is("AXSlider"),
        Role::SpinButton => is("AXIncrementor"),
        Role::ProgressIndicator => is("AXProgressIndicator"),
        Role::ScrollView => is("AXScrollArea"),
        Role::List | Role::ListBox => is("AXList"),
        Role::Menu => is("AXMenu"),
        Role::MenuItem => is("AXMenuItem"),
        Role::Dialog | Role::AlertDialog => with("AXGroup", "AXDialog"),
        Role::PasswordInput => with("AXTextField", "AXSecureTextField"),
        Role::SearchInput => with("AXTextField", "AXSearchField"),
        Role::MultilineTextInput => is("AXTextArea"),
        _ if node.is_text_input() => is("AXTextField"),
        _ if node.is_clickable(&common_filter) => is("AXButton"),
        _ if is_read_as_text(node) => is("AXStaticText"),
        _ => is("AXGroup"),
    }
}

/// Whether `node` is only read: a text, or a row or a merged group with no element inside it and
/// nothing that acts on it.
fn is_read_as_text(node: &NodeRef) -> bool {
    node.label_comes_from_value()
        || (matches!(
            node.role(),
            Role::ListItem | Role::Group | Role::GenericContainer
        ) && ElementRule::of(node) == ElementRule::Leaf
            && node.toggled().is_none()
            && !node.is_clickable(&common_filter))
}

/// Whether `node`'s label is the text it shows, which AppKit has as a text's value.
fn is_label_the_text(node: &NodeRef) -> bool {
    is_read_as_text(node) && (node.label_comes_from_value() || !node.has_value())
}

/// The label of `node`; none for a text, whose words are its value.
pub(super) fn label(node: &NodeRef) -> Option<String> {
    (!is_label_the_text(node)).then(|| mapping::label(node))?
}

/// The value of `node`: 0, 1 or 2 (mixed) for a state, 0 or 1 for a choice, the number of a
/// slider or a bar, or the text. A masked secret's is bullets (`mapping::value`).
pub(super) fn value(node: &NodeRef) -> Option<Value> {
    if is_label_the_text(node) {
        return mapping::label(node).map(Value::Text);
    }
    if let Some(toggled) = node.toggled() {
        return Some(Value::Whole(toggle_value(toggled)));
    }
    if node.role() == Role::Tab {
        return Some(Value::Whole(toggle_value(Toggled::from(
            node.is_selected() == Some(true),
        ))));
    }
    match node.numeric_value() {
        Some(number) => Some(Value::Number(number)),
        None => mapping::value(node).map(Value::Text),
    }
}

/// The text a number is said with, such as a slider's "Half"; none where the value is the text.
pub(super) fn value_description(node: &NodeRef) -> Option<String> {
    node.numeric_value()?;
    node.value()
}

/// Whether `node` is the chosen one of a set, or `None` where it is in none.
pub(super) fn is_chosen(node: &NodeRef) -> Option<bool> {
    node.is_selected()
}

/// The page scrolls, named as `NSScrollView` names them, with the core's action for each: both
/// name the way to the content that is shown next.
const PAGE_SCROLLS: [(&str, Action); 4] = [
    ("AXScrollUpByPage", Action::ScrollUp),
    ("AXScrollDownByPage", Action::ScrollDown),
    ("AXScrollLeftByPage", Action::ScrollLeft),
    ("AXScrollRightByPage", Action::ScrollRight),
];

/// The page scrolls `node` has room for.
pub(super) fn page_names(node: &NodeRef) -> Vec<&'static str> {
    PAGE_SCROLLS
        .iter()
        .filter(|(_, action)| node.supports_action(*action, &common_filter))
        .map(|(name, _)| *name)
        .collect()
}

/// The action of the page scroll `name`; `None` for any other name.
pub(super) fn page_action(name: &str) -> Option<Action> {
    PAGE_SCROLLS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, action)| *action)
}
