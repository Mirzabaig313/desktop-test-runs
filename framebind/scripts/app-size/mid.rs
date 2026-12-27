//! A text field and a list beside them: what an app with a form and a list weighs (scripts/check-app-size.sh).

use framebind_core::{EditBuffer, View, signal};
use framebind_widgets::{button, column, text, text_field, virtual_list};

fn app() -> impl View {
    let count = signal(0_u32);
    let name = signal(EditBuffer::new(""));
    column((
        text(move || count.get().to_string()),
        button("Add one").on_tap(move || count.update(|n| *n = n.saturating_add(1))),
        text_field(name).placeholder("Name"),
        virtual_list(|| 1_000, 48.0, |i| text(format!("Row {i}"))),
    ))
    .safe_area()
}

framebind_android::app!(|| framebind_android::AppConfig::new(app));
