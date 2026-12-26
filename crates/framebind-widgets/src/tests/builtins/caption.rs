//! `caption`: small text in the muted colour, for a line under a title.

use accesskit::Role;
use framebind_core::View;
use framebind_render::color::to_linear_premul;
use framebind_test::{Finder, TestApp};

use super::{assert_follows_theme_without_rebuild, glyph_box, glyph_colors, glyph_height};
use crate::{ColorRole, TypeRole, caption, column, default_theme, text};

/// An app showing `view` alone, in light or dark mode, drawn.
fn drawn(dark: bool, view: impl View + 'static) -> TestApp {
    let mut app = TestApp::new(move || column((view,)));
    if dark {
        app.app_mut().set_system_dark(true);
    }
    app.frame();
    app
}

#[test]
fn a_caption_is_caption_type_and_muted() {
    for dark in [false, true] {
        let muted = to_linear_premul(default_theme(dark).colors.get(ColorRole::OnSurfaceMuted));
        let mine = drawn(dark, caption("Updated today"));
        let colors = glyph_colors(&mine);
        assert!(!colors.is_empty(), "it draws glyphs");
        assert!(
            colors.iter().all(|c| {
                (0..3).all(|i| (c[i] / c[3].max(f32::EPSILON) - muted[i] / muted[3]).abs() < 0.01)
            }),
            "dark {dark}: the muted colour"
        );
        let caption_type = drawn(dark, text("Updated today").style(TypeRole::Caption));
        let body = drawn(dark, text("Updated today"));
        assert_eq!(
            glyph_box(&mine),
            glyph_box(&caption_type),
            "dark {dark}: caption type"
        );
        assert!(
            glyph_height(&mine) < glyph_height(&body),
            "dark {dark}: smaller than body"
        );
        assert_ne!(
            glyph_colors(&mine),
            glyph_colors(&body),
            "dark {dark}: not body ink"
        );
    }
}

#[test]
fn a_caption_follows_font_scale_without_a_rebuild() {
    let mut app = TestApp::new(|| column((caption("Updated today"),)));
    let ink = Finder::role(Role::Label);
    assert_follows_theme_without_rebuild(&mut app, |app| f64::from(glyph_height(app)), &[ink]);
}

#[test]
fn a_caption_at_rest_allocates_nothing() {
    let mut app = TestApp::new(|| column((caption("Updated today"),)));
    app.assert_steady();
}
