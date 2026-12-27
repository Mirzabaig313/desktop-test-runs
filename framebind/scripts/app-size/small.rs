//! A text and a button: what a first app weighs (scripts/check-app-size.sh).

use framebind_core::{View, signal};
use framebind_widgets::{button, column, text};

fn app() -> impl View {
    let count = signal(0_u32);
    column((
        text(move || count.get().to_string()),
        button("Add one").on_tap(move || count.update(|n| *n = n.saturating_add(1))),
    ))
    .safe_area()
}

framebind_android::app!(|| framebind_android::AppConfig::new(app));
