//! The name, the value and the error of a node.

use accesskit::{Invalid, Node};

use super::FieldText;

/// A text input (`field`) takes its value from its buffer, and its label is also its placeholder.
pub(super) fn set_label_value_error(
    node: &mut Node,
    label: Option<String>,
    value: Option<String>,
    error: Option<String>,
    field: Option<&FieldText>,
) {
    if let Some(label) = label {
        // AccessKit exposes a placeholder only while the input is empty, so the label stays the
        // name.
        if field.is_some() {
            node.set_placeholder(label.as_str());
        }
        node.set_label(label);
    }
    match field {
        Some(f) => node.set_value(f.value.as_str()),
        None => {
            if let Some(value) = value {
                node.set_value(value);
            }
        }
    }
    // A text input keeps its name and value beside the error.
    if let Some(message) = error {
        node.set_description(message);
        node.set_invalid(Invalid::True);
    }
}
