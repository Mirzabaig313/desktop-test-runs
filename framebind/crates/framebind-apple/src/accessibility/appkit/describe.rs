//! What a node is to AppKit, as plain values. The names are those of `NSAccessibilityConstants.h`,
//! which a test compares. The constant for `AXHeading` exists from macOS 26 only, so no code may
//! link it. The page scrolls have no constants: they are the actions `NSScrollView` lists.

use accesskit::{Action, Role, Toggled};
use accesskit_consumer::{NodeRef, common_filter};

use crate::accessibility::mapping::{self, ElementRule, toggle_value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Kind {
    pub(super) role: &'static str,
    pub(super) subrole: Option<&'static str>,
}

#[derive(Clone, PartialEq)]
pub(super) enum Value {
    Text(String),
    Number(f64),
    Whole(i64),
}

/// A text as its length, since it can be what a person typed.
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

/// A row or a merged group is a button when a click acts on it, a text when it is only read, and a
/// group when it holds elements. A dialog is a group with the dialog's subrole, since it is drawn
/// in the window and is none itself.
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

/// Whether `node` is only read: a text, or a row or a merged group with nothing inside that acts.
fn is_read_as_text(node: &NodeRef) -> bool {
    node.label_comes_from_value()
        || (matches!(
            node.role(),
            Role::ListItem | Role::Group | Role::GenericContainer
        ) && ElementRule::of(node) == ElementRule::Leaf
            && node.toggled().is_none()
            && !node.is_clickable(&common_filter))
}

/// Whether `node`'s label is the text it shows, which AppKit wants as its value.
fn is_label_the_text(node: &NodeRef) -> bool {
    is_read_as_text(node) && (node.label_comes_from_value() || !node.has_value())
}

/// None for a text, whose words are its value.
pub(super) fn label(node: &NodeRef) -> Option<String> {
    (!is_label_the_text(node)).then(|| mapping::label(node))?
}

/// 0, 1 or 2 (mixed) for a state, 0 or 1 for a choice, a number, or the text. A masked secret's
/// text is bullets.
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

/// The text a number is said with, such as a slider's "Half".
pub(super) fn value_description(node: &NodeRef) -> Option<String> {
    node.numeric_value()?;
    node.value()
}

/// `None` for a node that is not in a set.
pub(super) fn is_chosen(node: &NodeRef) -> Option<bool> {
    node.is_selected()
}

/// `NSScrollView`'s names and the core's actions. Both name the way to the content shown next.
const PAGE_SCROLLS: [(&str, Action); 4] = [
    ("AXScrollUpByPage", Action::ScrollUp),
    ("AXScrollDownByPage", Action::ScrollDown),
    ("AXScrollLeftByPage", Action::ScrollLeft),
    ("AXScrollRightByPage", Action::ScrollRight),
];

pub(super) fn page_names(node: &NodeRef) -> Vec<&'static str> {
    PAGE_SCROLLS
        .iter()
        .filter(|(_, action)| node.supports_action(*action, &common_filter))
        .map(|(name, _)| *name)
        .collect()
}

pub(super) fn page_action(name: &str) -> Option<Action> {
    PAGE_SCROLLS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, action)| *action)
}
