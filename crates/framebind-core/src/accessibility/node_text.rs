//! The texts of an element's node: its name, its value and its error.

use accesskit::{Invalid, Node};

use super::FieldText;

/// Sets `node`'s name, value and error from its semantics' `label`, `value` and `error`. A text
/// input (`field`) takes its value from its buffer instead, and its name is also its placeholder.
pub(super) fn set_label_value_error(
    node: &mut Node,
    label: Option<String>,
    value: Option<String>,
    error: Option<String>,
    field: Option<&FieldText>,
) {
    if let Some(label) = label {
        // Kept as the name too: AccessKit exposes a placeholder only while the input is
        // empty, and a field with text must still be named.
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
    // The error is neither the name nor the value: a text input keeps both.
    if let Some(message) = error {
        node.set_description(message);
        node.set_invalid(Invalid::True);
    }
}
