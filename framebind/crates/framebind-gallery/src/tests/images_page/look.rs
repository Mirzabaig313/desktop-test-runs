//! The Images page's look: the illustrations read on the card in both modes, and the page as a
//! screen of its own puts its large title where every root page puts it.

use accesskit::{Role, TreeUpdate};
use framebind_render::color::to_linear_premul;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{SOFT, contrast_ratio_linear, default_theme};

use crate::images::{TITLE, cards, photos};
use crate::tests::{node_box, phone};

/// The least contrast a layer has on the card: 3:1, the bar for graphics that carry meaning.
const MIN_LAYER_CONTRAST: f32 = 3.0;

/// The side under which a glyph is text, not an illustration's layer, in dp.
const MAX_TEXT_GLYPH_DP: f32 = 32.0;

#[test]
fn illustrations_read_on_the_card_in_both_modes() {
    let scale = TestAppConfig::default().scale;
    for dark in [false, true] {
        let mut app = TestApp::new(cards::illustrations);
        app.app_mut().set_system_dark(dark);
        app.settle();
        let surface = to_linear_premul(default_theme(dark).colors.surface);
        let layers: Vec<[f32; 4]> = app
            .scene()
            .glyph_instances()
            .filter(|g| g.bounds[2] > MAX_TEXT_GLYPH_DP * scale)
            .map(|g| g.color)
            .collect();
        assert_eq!(layers.len(), 6, "dark {dark}: three pictures of two layers");
        for (i, &layer) in layers.iter().enumerate() {
            let ratio = contrast_ratio_linear(layer, surface);
            assert!(
                ratio >= MIN_LAYER_CONTRAST,
                "dark {dark}: layer {i} {layer:?} is {ratio:.2}:1 on the card"
            );
        }
        // Several colours: each picture's two layers differ.
        for pair in layers.chunks(2) {
            assert_ne!(pair[0], pair[1], "dark {dark}: one picture, two colours");
        }
    }
}

/// The x of the node of `role` named `label` in `u`, in dp.
fn x_of(u: &TreeUpdate, role: Role, label: &str) -> f64 {
    u.nodes
        .iter()
        .find(|(_, n)| n.role() == role && n.label() == Some(label))
        .and_then(|(_, n)| n.bounds())
        .unwrap_or_else(|| panic!("a {role:?} {label} with bounds"))
        .x0
}

#[test]
fn the_title_sits_at_the_page_margin() {
    // A root page's large title, the Fields tab's: where a page with no Back puts its title.
    let mut root = phone();
    root.settle();
    let tab = node_box(&mut root, Role::Tab, "Fields");
    root.tap(tab);
    root.settle();
    let root_x = x_of(
        &super::super::accessibility::tree(&mut root.app),
        Role::Heading,
        "Fields",
    );

    let mut app = TestApp::new(|| crate::images_lab(SOFT, None));
    app.settle();
    let tree = app.tree();
    let title_x = x_of(tree, Role::Heading, TITLE);
    assert_eq!(title_x, root_x, "the title sits where a root page's does");
    // Inset from the edge, at least as far as the page's content: the hero, the list's first
    // row, sits at the side margin of every card below it.
    assert!(
        title_x >= x_of(tree, Role::Image, photos::HERO_LABEL),
        "the title is inset: {title_x}"
    );
}
