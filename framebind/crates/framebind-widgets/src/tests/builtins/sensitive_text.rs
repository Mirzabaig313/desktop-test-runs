//! `Text::sensitive`: a text that shows a secret.

use accesskit::Role;
use framebind_core::testing::instances;
use framebind_core::{
    BuildCx, Dimension, ElementId, GlassModel, GlassStyle, LayoutStyle, Offsets, Position, Rgba,
    View, Visual,
};
use framebind_test::{Finder, TestApp};

use crate::{Text, text};

/// A merged card of a title and `code`.
fn merged_card(code: fn() -> Text) -> TestApp {
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let card = cx.element();
            let kids = [text("Recovery code").build(cx), code().build(cx)];
            cx.set_children(card, &kids);
            cx.set_merge_semantics(card, true);
            card
        }
    });
    app.settle();
    app
}

#[test]
fn a_sensitive_text_joins_no_merged_name() {
    // The core keeps a text it knows to be a secret out of a merged name.
    let name = |code| merged_card(code).node(&Finder::role(Role::Group)).label;
    assert_eq!(
        name(|| text("7431").sensitive()).as_deref(),
        Some("Recovery code")
    );
    assert_eq!(
        name(|| text("7431")).as_deref(),
        Some("Recovery code, 7431")
    );
}

/// Whether a glass bar over `code` is drawn as its solid fallback. `None` in a build of the core
/// without its `glass` feature, where every glass is.
fn bar_over_is_solid(code: fn() -> Text) -> Option<bool> {
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let root = cx.element();
            let code = code().build(cx);
            let bar = cx.element();
            cx.bind_layout(bar, || LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    start: Some(0.0),
                    top: Some(0.0),
                    ..Offsets::default()
                },
                width: Dimension::Dp(200.0),
                height: Dimension::Dp(48.0),
                ..LayoutStyle::default()
            });
            let white = |alpha| Rgba(255, 255, 255, alpha);
            let blurred = GlassModel::IDENTITY.with_blur_dp(12.0);
            let glass = GlassStyle::new(white(60), white(255)).with_model(blurred, blurred);
            cx.bind_visual(bar, move || Visual::default().glass(glass));
            cx.set_children(root, &[code, bar]);
            root
        }
    });
    app.settle();
    let drawn = instances(app.scene());
    drawn
        .glass
        .first()
        .map(|g| format!("{g:?}").contains("flags: 1"))
}

#[test]
fn glass_over_a_sensitive_text_is_solid() {
    if let Some(over_plain) = bar_over_is_solid(|| text("7431")) {
        assert!(!over_plain);
        assert_eq!(bar_over_is_solid(|| text("7431").sensitive()), Some(true));
    }
}
