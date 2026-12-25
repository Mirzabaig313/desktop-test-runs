//! Each app shape draws what it exists to measure, at both configurations in both themes.

use framebind_core::Scene;
use framebind_core::testing;
use framebind_render::color::to_linear_premul;
use framebind_render::instances::{GlyphInstance, QuadInstance};
use framebind_render::scene::Kind;
use framebind_widgets::{RADIUS, default_theme};

use super::super::accessibility::{holding, one, tree};
use super::{
    Shown, at_every_config_and_theme, fingerprint, frames, frames_of, glyph_area, named,
    paint_order, visible, within,
};
use crate::scene_set::feed::SPINNER_DP;
use crate::scene_set::{Config, SAFE_AREA, SceneId, form};

/// The cards of a feed frame: `Surface` quads with the card's radius, in paint order.
pub(super) fn cards(scene: &Scene, config: Config, dark: bool) -> Vec<(usize, QuadInstance)> {
    let surface = to_linear_premul(default_theme(dark).colors.surface);
    let radius = RADIUS.l * config.scale;
    let quads = testing::instances(scene).quads;
    quads
        .into_iter()
        .enumerate()
        .filter(|(_, q)| q.fill == surface && q.radii == [radius; 4])
        .collect()
}

#[test]
fn card_feed_draws_a_hairline_card_and_no_shadow() {
    at_every_config_and_theme(|config, dark| {
        let f = frames(SceneId::CardFeed, config, dark);
        let scrolled = named(&f, "scrolled");
        let drawn = cards(scrolled, config, dark);
        assert!(drawn.len() >= 2, "cards are drawn");
        // Edges come from a 1 dp `Separator` line, and a resting card casts no shadow.
        let line = to_linear_premul(default_theme(dark).colors.separator);
        for (_, card) in &drawn {
            assert_eq!(card.border, line, "{card:?}");
            assert_eq!(card.border_width, config.scale, "{card:?}");
        }
        assert!(testing::instances(scrolled).shadows.is_empty());
        // Two frames 1 px apart: every card moved up by one pixel.
        let next = cards(named(&f, "scrolled 1 px down"), config, dark);
        assert_eq!(next.len(), drawn.len());
        for ((_, a), (_, b)) in drawn.iter().zip(&next) {
            assert!(
                (a.bounds[1] - b.bounds[1] - 1.0).abs() < 0.01,
                "{a:?} {b:?}"
            );
        }
    });
}

#[test]
fn a_dialog_draws_one_shadow_under_its_card() {
    at_every_config_and_theme(|config, dark| {
        let f = frames(SceneId::StackedSheets, config, dark);
        let dialog = named(&f, "dialog");
        let t = default_theme(dark);
        let level = t.levels.overlay;
        let style = level.shadow.expect("a dialog casts a shadow");
        let fill = match t.materials.sheet {
            framebind_widgets::Material::Solid(role) => t.colors.get(role),
            _ => t.colors.surface,
        };
        let radius = level.radius * config.scale;
        let instances = testing::instances(dialog);
        let cards: Vec<_> = instances
            .quads
            .iter()
            .filter(|q| q.fill == to_linear_premul(fill) && q.radii == [radius; 4])
            .collect();
        assert_eq!(cards.len(), 1, "one dialog card");
        assert_eq!(instances.shadows.len(), 1, "one shadow");
        // The shadow is the card's box moved down by the level's offset, with its radius.
        let (card, shadow) = (cards[0], instances.shadows[0]);
        let moved = [
            card.bounds[0],
            card.bounds[1] + style.dy * config.scale,
            card.bounds[2],
            card.bounds[3],
        ];
        assert!(
            shadow
                .bounds
                .iter()
                .zip(moved)
                .all(|(a, b)| (a - b).abs() < 0.01),
            "{shadow:?} under {card:?}"
        );
        assert_eq!(shadow.radius, card.radii[0]);
    });
}

/// The sheet: the `Surface` quad over the lower 60% of the surface, with its index.
fn sheet(scene: &Scene, config: Config, dark: bool) -> Option<(usize, QuadInstance)> {
    let (w, h) = (config.width_px as f32, config.height_px as f32);
    let surface = to_linear_premul(default_theme(dark).colors.surface);
    let quads = testing::instances(scene).quads;
    quads.into_iter().enumerate().find(|(_, q)| {
        q.fill == surface
            && q.radii == [0.0; 4]
            && (q.bounds[1] - 0.4 * h).abs() < 1.0
            && (q.bounds[3] - 0.6 * h).abs() < 1.0
            && q.bounds[2] == w
    })
}

/// How many cards and glyphs of the page lie wholly under the sheet, painted before it: the
/// content the sheet hides. At each configuration, both themes alike.
fn hidden_under_sheet(config: Config) -> (usize, usize) {
    match config.name {
        "Poco X8 Pro" => (1, 189),
        "Pixel 6" => (2, 176),
        other => panic!("no count for {other}"),
    }
}

/// The sheet frame: the stated cards and glyphs lie wholly under the sheet, painted before it.
fn check_sheet_frame(scene: &Scene, config: Config, dark: bool) {
    let (s, sheet_quad) = sheet(scene, config, dark).expect("the sheet");
    let sheet_at = paint_order(scene, Kind::Quad, s);
    let cards_under = cards(scene, config, dark)
        .iter()
        .filter(|(i, q)| {
            within(q.bounds, sheet_quad.bounds) && paint_order(scene, Kind::Quad, *i) < sheet_at
        })
        .count();
    let glyphs = testing::instances(scene).glyphs;
    let glyphs_under = glyphs
        .iter()
        .enumerate()
        .filter(|(i, g)| {
            within(g.bounds, sheet_quad.bounds) && paint_order(scene, Kind::Glyph, *i) < sheet_at
        })
        .count();
    assert_eq!(
        (cards_under, glyphs_under),
        hidden_under_sheet(config),
        "{} dark={dark}",
        config.name
    );
}

/// The dialog frame: the sheet is still drawn, the scrim over it, and after the scrim only the
/// dialog's card and what is in it.
fn check_dialog_frame(scene: &Scene, config: Config, dark: bool) {
    let (w, h) = (config.width_px as f32, config.height_px as f32);
    let (s, _) = sheet(scene, config, dark).expect("the sheet stays under the dialog");
    let quads = testing::instances(scene).quads;
    let scrim = quads
        .iter()
        .position(|q| q.fill[3] < 1.0 && visible(q.bounds, q.clip) == Some([0.0, 0.0, w, h]))
        .expect("a full-surface translucent quad");
    let scrim_at = paint_order(scene, Kind::Quad, scrim);
    assert!(
        paint_order(scene, Kind::Quad, s) < scrim_at,
        "the scrim is over the sheet"
    );
    let t = default_theme(dark);
    let sheet = match t.materials.sheet {
        framebind_widgets::Material::Solid(role) => t.colors.get(role),
        _ => t.colors.surface,
    };
    let card = quads[scrim + 1..]
        .iter()
        .find(|q| q.fill == to_linear_premul(sheet))
        .expect("the dialog's card");
    let later: Vec<_> = testing::instances(scene)
        .glyphs
        .iter()
        .enumerate()
        .filter(|(i, _)| paint_order(scene, Kind::Glyph, *i) > scrim_at)
        .map(|(_, g)| g.bounds)
        .collect();
    assert!(!later.is_empty(), "the dialog's text");
    assert!(later.iter().all(|b| within(*b, card.bounds)), "{later:?}");
    let quads_after = quads[scrim + 1..]
        .iter()
        .all(|q| within(q.bounds, card.bounds));
    assert!(
        quads_after,
        "only the dialog's card and its parts after the scrim"
    );
}

#[test]
fn stacked_sheets_hide_cards_under_the_sheet_then_a_scrim_covers_both() {
    at_every_config_and_theme(|config, dark| {
        let f = frames(SceneId::StackedSheets, config, dark);
        let alone = sheet(named(&f, "cards"), config, dark);
        assert!(alone.is_none(), "the cards alone");
        check_sheet_frame(named(&f, "sheet"), config, dark);
        check_dialog_frame(named(&f, "dialog"), config, dark);
    });
}

/// S8's scale: the dialog panel is drawn at 0.95 of its laid-out size.
const DIALOG_SCALE: f32 = 0.95;

/// Whether a glyph's quad differs in size from its source rectangle: a scaled glyph.
fn is_scaled(g: &GlyphInstance) -> bool {
    g.bounds[2] != g.uv[2] || g.bounds[3] != g.uv[3]
}

#[test]
fn the_panel_draws_at_point_nine_five() {
    at_every_config_and_theme(|config, dark| {
        let f = frames(SceneId::DialogScaled, config, dark);
        let instances = testing::instances(named(&f, "settled"));
        // The panel's text and icon are the glyphs of the dialog, each at 0.95 of its raster;
        // the cards and the sheet under the scrim are unscaled.
        let scaled: Vec<_> = instances.glyphs.iter().filter(|g| is_scaled(g)).collect();
        assert!(scaled.len() > 10, "the panel's glyphs: {}", scaled.len());
        assert!(
            scaled.len() < instances.glyphs.len(),
            "the page's glyphs are not scaled"
        );
        for g in &scaled {
            let (w, h) = (g.uv[2] * DIALOG_SCALE, g.uv[3] * DIALOG_SCALE);
            assert!(
                (g.bounds[2] - w).abs() < 1e-3 && (g.bounds[3] - h).abs() < 1e-3,
                "glyph {g:?} is not at {DIALOG_SCALE}"
            );
        }
        // The panel's radius is the dialog's multiplied by the scale; no unscaled card has it.
        let surface = to_linear_premul(default_theme(dark).colors.surface);
        let radius = RADIUS.l * DIALOG_SCALE * config.scale;
        let panels: Vec<_> = instances
            .quads
            .iter()
            .filter(|q| q.fill == surface && (q.radii[0] - radius).abs() < 1e-3)
            .collect();
        assert_eq!(panels.len(), 1, "one panel at the scaled radius");
        // The scale is about the panel's centre: the panel is laid out centred in the window
        // inside the system bars, and its centre is where it was drawn at scale 1.
        let [x, y, w, h] = panels[0].bounds;
        let laid_out_centre = (
            config.width_px as f32 / 2.0,
            (SAFE_AREA.top * config.scale + config.height_px as f32
                - SAFE_AREA.bottom * config.scale)
                / 2.0,
        );
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        assert!(
            (cx - laid_out_centre.0).abs() < 0.51 && (cy - laid_out_centre.1).abs() < 0.51,
            "the panel's centre ({cx}, {cy}) is not the laid-out centre {laid_out_centre:?}"
        );
    });
}

/// The least share of the surface the text page's glyph rectangles cover, in every frame. Body
/// text on its lines, inside the page's margins, covers 19.2% to 21.1% at both configurations
/// (Soft's 16 dp body on a 24 dp line, measured 2026-12-09; 20.9% to 23.1% on the old 1.3 line
/// height); 0.18 is the floor below which the page no longer fills the screen with text, the
/// shape the scene stands for.
const TEXT_PAGE_MIN_GLYPH_SHARE: f32 = 0.18;

#[test]
fn the_text_page_scrolls_and_grows_with_the_font_scale() {
    at_every_config_and_theme(|config, dark| {
        let f = frames(SceneId::TextPage, config, dark);
        let print = |name| fingerprint(named(&f, name));
        assert!(print("top") != print("scrolled"));
        assert!(print("top at font scale 1.3") != print("scrolled at font scale 1.3"));
        let area = |name| glyph_area(named(&f, name));
        assert!(area("top at font scale 1.3") > area("top"));
        assert!(area("scrolled at font scale 1.3") > area("scrolled"));
        let surface = (config.width_px * config.height_px) as f32;
        for name in [
            "top",
            "scrolled",
            "top at font scale 1.3",
            "scrolled at font scale 1.3",
        ] {
            let share = area(name) / surface;
            assert!(
                share >= TEXT_PAGE_MIN_GLYPH_SHARE,
                "{name} at {}: glyphs cover {share}",
                config.name
            );
        }
    });
}

/// The quads with a border that shows, in paint order.
fn bordered(scene: &Scene) -> Vec<(usize, QuadInstance)> {
    let quads = testing::instances(scene).quads;
    quads
        .into_iter()
        .enumerate()
        .filter(|(_, q)| q.border_width > 0.0 && q.border[3] > 0.0)
        .collect()
}

/// Every field of each glyph, to compare: a glyph's `Debug` leaves its place and size out.
fn glyph_fields(glyphs: &[GlyphInstance]) -> Vec<[[f32; 4]; 4]> {
    let fields = |g: &GlyphInstance| [g.bounds, g.uv, g.color, g.clip];
    glyphs.iter().map(fields).collect()
}

/// The quads of `b` whose index or content differs from `a`'s, after checking that the two
/// have as many.
fn differing_quads(a: &Scene, b: &Scene) -> Vec<usize> {
    let (a, b) = (testing::instances(a).quads, testing::instances(b).quads);
    assert_eq!(a.len(), b.len());
    (0..a.len())
        .filter(|&i| format!("{:?}", a[i]) != format!("{:?}", b[i]))
        .collect()
}

/// The glyphs drawn in the text viewport of the field whose box is `field`: those inside the
/// box and clipped to it (the eye button's icon is not).
fn field_text(glyphs: &[GlyphInstance], field: [f32; 4]) -> Vec<GlyphInstance> {
    glyphs
        .iter()
        .filter(|g| within(g.bounds, field) && within(g.clip, field))
        .copied()
        .collect()
}

fn check_form_frames(f: &super::Frames, config: Config, dark: bool) {
    let colors = default_theme(dark).colors;
    let calm = named(f, "no focus");
    let fields = bordered(calm);
    assert_eq!(fields.len(), 3, "the three fields' borders");
    let button = testing::instances(calm)
        .quads
        .iter()
        .any(|q| q.fill == to_linear_premul(colors.primary_fill) && q.border_width == 0.0);
    assert!(button, "the primary button");
    // Focused, the first field's border alone changes: Primary, 2 dp. The off half of the
    // blink still pushes the caret's quad, transparent, so it is taken out first.
    let focused = named(f, "caret off");
    let off = testing::instances(focused);
    let hidden: Vec<usize> = (0..off.quads.len())
        .filter(|&i| off.quads[i].fill == [0.0; 4])
        .collect();
    assert_eq!(hidden.len(), 1, "one transparent quad: the hidden caret");
    let mut without_caret = off.quads.clone();
    without_caret.remove(hidden[0]);
    let calm_quads = testing::instances(calm).quads;
    assert_eq!(calm_quads.len(), without_caret.len());
    let changed: Vec<usize> = (0..calm_quads.len())
        .filter(|&i| format!("{:?}", calm_quads[i]) != format!("{:?}", without_caret[i]))
        .collect();
    let (first, before) = fields[0];
    assert_eq!(changed, [first], "only the first field's border");
    let after = without_caret[first];
    assert_eq!(after.bounds, before.bounds);
    assert_eq!(after.border, to_linear_premul(colors.primary));
    assert_eq!(before.border, to_linear_premul(colors.field_border));
    assert_eq!(after.border_width, 2.0 * config.scale);
    assert_eq!(before.border_width, 1.0 * config.scale);
    // The caret frames differ by the caret quad's colour alone: it is in both, in one place in
    // the draw order, shown in Primary and hidden transparent.
    let on = testing::instances(named(f, "caret on"));
    assert_eq!(glyph_fields(&on.glyphs), glyph_fields(&off.glyphs));
    assert_eq!(on.quads.len(), off.quads.len(), "the caret is in both");
    let differing: Vec<usize> = (0..on.quads.len())
        .filter(|&i| format!("{:?}", on.quads[i]) != format!("{:?}", off.quads[i]))
        .collect();
    assert_eq!(differing, hidden, "the caret's quad alone differs");
    let caret = hidden[0];
    assert_eq!(on.quads[caret].fill, to_linear_premul(colors.primary));
    // Every other field of the quad is the same (border width, radii and clip included).
    let mut hidden_caret = on.quads[caret];
    hidden_caret.fill = [0.0; 4];
    assert_eq!(
        format!("{hidden_caret:?}"),
        format!("{:?}", off.quads[caret]),
        "the hidden caret is the shown one with its fill replaced"
    );
    // The secret field draws one mask dot per character of the secret, all one shape on one
    // line (the atlas region differs with the dot's sub-pixel position, so it is not compared).
    let dots = field_text(&testing::instances(calm).glyphs, fields[2].1.bounds);
    assert_eq!(
        dots.len(),
        form::SECRET.chars().count(),
        "{} dark={dark}",
        config.name
    );
    let same =
        |g: &GlyphInstance| g.bounds[1] == dots[0].bounds[1] && g.bounds[3] == dots[0].bounds[3];
    assert!(dots.iter().all(same), "mask dots, not text: {dots:?}");
}

#[test]
fn the_form_draws_borders_caret_and_masked_secret() {
    at_every_config_and_theme(|config, dark| {
        let mut shown = Shown::new(SceneId::Form, config, dark);
        let f = frames_of(&mut shown, SceneId::Form);
        check_form_frames(&f, config, dark);
        // The caret's blink at its deadline shows the caret again.
        let back_on = shown.after_deadline();
        let on = named(&f, "caret on");
        assert_eq!(
            fingerprint(&back_on),
            fingerprint(on),
            "the blink turns it on"
        );
        // The secret is masked for accessibility services too: the field reads as dots.
        let u = tree(&mut shown.app);
        assert_eq!(holding(&u, form::SECRET), []);
        let field = one(&u, accesskit::Role::PasswordInput, "Password");
        let (_, node) = u.nodes.iter().find(|(id, _)| *id == field).expect("there");
        let bullets = "•".repeat(form::SECRET.chars().count());
        assert_eq!(node.value(), Some(bullets.as_str()));
    });
}

/// The quads of `b` that differ from `a`'s, after checking that nothing else differs.
fn changed_quads(a: &Scene, b: &Scene) -> Vec<[f32; 4]> {
    let (ai, bi) = (testing::instances(a), testing::instances(b));
    assert_eq!(format!("{:?}", ai.shadows), format!("{:?}", bi.shadows));
    assert_eq!(glyph_fields(&ai.glyphs), glyph_fields(&bi.glyphs));
    assert_eq!(format!("{:?}", ai.lines), format!("{:?}", bi.lines));
    let quads = bi.quads;
    differing_quads(a, b)
        .into_iter()
        .map(|i| quads[i].bounds)
        .collect()
}

#[test]
fn the_spinner_steps_change_only_the_spinner() {
    at_every_config_and_theme(|config, dark| {
        let f = frames(SceneId::SmallChange, config, dark);
        assert_eq!(f.len(), 11, "rest and ten steps");
        // The spinner's box, and a pixel for the antialiased edge.
        let side = SPINNER_DP * config.scale + 1.0;
        for pair in f.windows(2) {
            let changed = changed_quads(&pair[0].1, &pair[1].1);
            assert!(!changed.is_empty(), "{}: the spinner stepped", pair[1].0);
            let x0 = changed.iter().map(|b| b[0]).fold(f32::MAX, f32::min);
            let y0 = changed.iter().map(|b| b[1]).fold(f32::MAX, f32::min);
            let x1 = changed.iter().map(|b| b[0] + b[2]).fold(f32::MIN, f32::max);
            let y1 = changed.iter().map(|b| b[1] + b[3]).fold(f32::MIN, f32::max);
            assert!(x1 - x0 <= side && y1 - y0 <= side, "{changed:?}");
        }
    });
}

/// The glyphs of each page in a frame of S7, by their clip, which moves with the page: the
/// text page's starts right of the surface's left edge while it slides in or is held; the
/// feed's starts at the left edge and, while the feed is pushed aside, ends short of the right.
fn pages(scene: &Scene, w: f32) -> (Vec<GlyphInstance>, Vec<GlyphInstance>) {
    let glyphs = testing::instances(scene).glyphs;
    let feed = glyphs
        .iter()
        .filter(|g| g.clip[0] == 0.0 && g.clip[0] + g.clip[2] < w)
        .copied()
        .collect();
    let text = glyphs.iter().filter(|g| g.clip[0] > 0.0).copied().collect();
    (feed, text)
}

/// The right edge of the feed's clip and the left edge of the text page's, in px.
fn page_edges(feed: &[GlyphInstance], text: &[GlyphInstance]) -> (f32, f32) {
    (feed[0].clip[0] + feed[0].clip[2], text[0].clip[0])
}

fn check_transition_frames(f: &super::Frames, config: Config) {
    let w = config.width_px as f32;
    let prints: Vec<_> = f.iter().map(|(n, s)| (n, fingerprint(s))).collect();
    for (i, (a, pa)) in prints.iter().enumerate() {
        for (b, pb) in &prints[i + 1..] {
            assert!(pa != pb, "{a} and {b} draw the same");
        }
    }
    // Both pages are drawn in every slide frame, and both move between frames: their clips,
    // and the glyphs at their moving edges.
    let mut last: Option<((f32, f32), (f32, f32))> = None;
    for name in ["slide frame 3", "slide frame 6", "slide frame 9"] {
        let (feed, text) = pages(named(f, name), w);
        assert!(
            !feed.is_empty() && !text.is_empty(),
            "{name}: both pages are drawn"
        );
        let edges = page_edges(&feed, &text);
        let feed_right = feed.iter().map(|g| g.bounds[0]).fold(f32::MIN, f32::max);
        let text_left = text.iter().map(|g| g.bounds[0]).fold(f32::MAX, f32::min);
        if let Some((e, (fr, tl))) = last {
            assert!(
                edges.0 < e.0 && edges.1 < e.1,
                "{name}: both pages slide left"
            );
            assert!(
                feed_right != fr && text_left != tl,
                "{name}: both pages' glyphs move"
            );
        }
        last = Some((edges, (feed_right, text_left)));
    }
    // At rest the text page is not clipped; held half way it has moved towards the end edge,
    // by at most 8% of the width.
    assert!(
        pages(named(f, "text page"), w).1.is_empty(),
        "the page rests in place"
    );
    let (_, held) = pages(named(f, "back held half way"), w);
    let shift = held.first().expect("the held page is shifted").clip[0];
    assert!(shift > 1.0 && shift <= 0.08 * w + 1.0, "held at {shift}");
}

#[test]
fn the_transition_moves_both_pages_and_holds_a_back_gesture() {
    at_every_config_and_theme(|config, dark| {
        let mut shown = Shown::new(SceneId::Transition, config, dark);
        let f = frames_of(&mut shown, SceneId::Transition);
        check_transition_frames(&f, config);
        // The held gesture's timeout drops it: the page springs back where it rests.
        let dropped = shown.after_deadline();
        assert!(
            fingerprint(&dropped) == fingerprint(named(&f, "text page")),
            "the timeout springs the page back at {} dark={dark}",
            config.name
        );
    });
}
