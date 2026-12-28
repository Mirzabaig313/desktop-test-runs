//! `Debug` of the builders gives a name, never the text a builder holds.

use crate::{button, list_row, snackbar, text};

#[test]
fn a_builder_prints_its_name_alone() {
    assert_eq!(format!("{:?}", text("correct horse")), "Text { .. }");
    assert_eq!(format!("{:?}", button("correct horse")), "Button { .. }");
    assert_eq!(
        format!("{:?}", list_row("Password").value("correct horse")),
        "ListRow { .. }"
    );
    assert_eq!(
        format!("{:?}", snackbar("correct horse")),
        "Snackbar { .. }"
    );
}
