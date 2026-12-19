//! The tokens of the switch, the grouped list, the tab bar, the chip, the top bar, the search
//! field, the checkbox, the radio and the slider: the colour roles, the two type roles and the
//! nine style structs, against the design's tables (9.6.1 to 9.6.9), and the values that existed
//! before them, which must not move. The numbers are the design's, written out here and not read
//! back from the look; a value the design does not give is marked proposed.

use accesskit::Role;
use framebind_core::{Density, Rgba, ShadowStyle};
use framebind_test::{TestApp, TestAppConfig};

use super::contrast;
use crate::{
    Accent, ButtonShape, CheckboxStyle, ChipStyle, ColorRole, Colors, Controls, ListStyle,
    LookInput, RadioStyle, SOFT, SearchStyle, SegmentedStyle, SliderStyle, SwitchStyle,
    TabBarStyle, ToggleShape, TopBarStyle, TypeRole, TypeScale, TypeStyle, column, text,
};

fn soft(dark: bool, density: Density) -> crate::Theme {
    SOFT.theme(LookInput::new(dark, density, false, false, false))
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Rgba {
    Rgba(r, g, b, a)
}

const WHITE: Rgba = rgba(255, 255, 255, 255);

/// `top` laid over the opaque `base`, each channel rounded, as a surface paints it.
fn over(top: Rgba, base: Rgba) -> Rgba {
    let alpha = f64::from(top.3) / 255.0;
    let mix = |t: u8, b: u8| (f64::from(t) * alpha + f64::from(b) * (1.0 - alpha)).round() as u8;
    Rgba(
        mix(top.0, base.0),
        mix(top.1, base.1),
        mix(top.2, base.2),
        255,
    )
}

/// The new roles of 9.6.5 and the mock-up, light then dark, Soft. Tile roles are `Fill` and
/// `OnTile` is `Icon`.
const NEW_ROLES: [(ColorRole, Rgba, Rgba); 19] = [
    // Accent on controls: indigo 600, and indigo 500 in dark (3.97:1 on the dark surface).
    (
        ColorRole::ControlAccent,
        rgba(79, 70, 229, 255),
        rgba(99, 102, 241, 255),
    ),
    (
        ColorRole::SwitchOn,
        rgba(79, 70, 229, 255),
        rgba(99, 102, 241, 255),
    ),
    (
        ColorRole::TileBlue,
        rgba(244, 244, 245, 255),
        rgba(39, 39, 42, 255),
    ),
    (
        ColorRole::TileOrange,
        rgba(244, 244, 245, 255),
        rgba(39, 39, 42, 255),
    ),
    (
        ColorRole::TilePurple,
        rgba(244, 244, 245, 255),
        rgba(39, 39, 42, 255),
    ),
    (
        ColorRole::TileIndigo,
        rgba(244, 244, 245, 255),
        rgba(39, 39, 42, 255),
    ),
    (
        ColorRole::TileGreen,
        rgba(244, 244, 245, 255),
        rgba(39, 39, 42, 255),
    ),
    (
        ColorRole::OnTile,
        rgba(63, 63, 70, 255),
        rgba(212, 212, 216, 255),
    ),
    // Field border on hover: zinc 600, and zinc 400 in dark.
    (
        ColorRole::FieldBorderHover,
        rgba(82, 82, 91, 255),
        rgba(161, 161, 170, 255),
    ),
    // Accent tint 0.08 and 0.14 in light, indigo 400 at 0.12 and 0.20 in dark.
    (
        ColorRole::AccentTint,
        rgba(79, 70, 229, 20),
        rgba(129, 140, 248, 31),
    ),
    (
        ColorRole::AccentTintStrong,
        rgba(79, 70, 229, 36),
        rgba(129, 140, 248, 51),
    ),
    // Faint: zinc 400 and 500. Icons: zinc 700 and 300.
    (
        ColorRole::OnSurfaceFaint,
        rgba(161, 161, 170, 255),
        rgba(113, 113, 122, 255),
    ),
    (
        ColorRole::Icon,
        rgba(63, 63, 70, 255),
        rgba(212, 212, 216, 255),
    ),
    // Chip on: zinc 900 with a zinc 50 label, and zinc 50 with zinc 950 in dark.
    (
        ColorRole::ChipOn,
        rgba(24, 24, 27, 255),
        rgba(250, 250, 250, 255),
    ),
    (
        ColorRole::OnChipOn,
        rgba(250, 250, 250, 255),
        rgba(9, 9, 11, 255),
    ),
    // Fill pressed: zinc 200, and zinc 700 in dark.
    (
        ColorRole::FillPressed,
        rgba(228, 228, 231, 255),
        rgba(63, 63, 70, 255),
    ),
    (ColorRole::SwitchKnob, WHITE, WHITE),
    // The off track: zinc 500 in both themes; one step stronger on hover.
    (
        ColorRole::SwitchOff,
        rgba(113, 113, 122, 255),
        rgba(113, 113, 122, 255),
    ),
    (
        ColorRole::SwitchOffHover,
        rgba(82, 82, 91, 255),
        rgba(161, 161, 170, 255),
    ),
];

#[test]
fn soft_colour_roles_match_the_design() {
    for (dark, name) in [(false, "light"), (true, "dark")] {
        let colors = soft(dark, Density::Touch).colors;
        for (role, light, dark_value) in NEW_ROLES {
            let want = if dark { dark_value } else { light };
            assert_eq!(colors.get(role), want, "{name} {role:?}");
        }
    }
}

/// The shadow of Soft's switch knob: 0 1px 2px at zinc 950 and 0.2 (sigma 1).
const SOFT_KNOB_SHADOW: ShadowStyle = ShadowStyle::new(1.0, 1.0, Rgba(9, 9, 11, 51));

#[test]
fn soft_control_tokens_match_the_design() {
    for dark in [false, true] {
        let touch = soft(dark, Density::Touch).controls;
        // 9.6.9: switch 44 x 26 with a 22 dp knob at inset 2; the knob widens 4 dp when pressed.
        assert_eq!(
            touch.switch,
            SwitchStyle::new(44.0, 26.0, 22.0, 2.0, 4.0, SOFT_KNOB_SHADOW),
            "switch touch"
        );
        // 9.6.9 and 9.6.2: rows 56 and 68, a 16 dp padding, a 32 dp tile, a 40 dp avatar, 24 dp
        // above a section; the mock-up: a 12 dp gap and a 9 dp tile with a hairline.
        assert_eq!(
            touch.list,
            ListStyle::new(56.0, 68.0, 16.0, 32.0, 40.0, 16.0, 24.0)
                .with_leading_gap(12.0)
                .with_tile(9.0, Some((1.0, ColorRole::Separator))),
            "list touch"
        );
        // 9.6.6: the bottom bar is 80 dp, a 56 x 30 pill, a 22 dp icon, its label at 12 and 500.
        assert_eq!(
            touch.tab_bar,
            TabBarStyle::new(80.0, 72.0, 56.0, 30.0, 22.0, 0.0, 0.0)
                .with_pill_role(ColorRole::AccentTint)
                .with_label(12.0, 500),
            "tab bar touch"
        );
        assert!(!touch.tab_bar.label_in_pill);
        assert_eq!(
            touch.chip,
            ChipStyle::new(32.0, 12.0, 8.0, 14.0).with_fill(ColorRole::Surface)
        );
        assert_eq!(touch.top_bar, TopBarStyle::new(64.0, 64.0, 40.0, 20.0));
        assert_eq!(
            touch.search,
            SearchStyle::new(false, ColorRole::Surface, Some(ColorRole::FieldBorder))
        );

        let compact = soft(dark, Density::Compact).controls;
        assert_eq!(
            compact.switch,
            SwitchStyle::new(32.0, 18.0, 14.0, 2.0, 4.0, SOFT_KNOB_SHADOW),
            "switch compact"
        );
        assert_eq!(
            compact.list,
            ListStyle::new(32.0, 44.0, 10.0, 22.0, 22.0, 10.0, 16.0)
                .with_leading_gap(10.0)
                .with_tile(6.0, Some((1.0, ColorRole::Separator))),
            "list compact"
        );
        // A narrow `Compact` window shows the bottom bar (M4 a), at `Touch`'s sizes.
        assert_eq!(compact.tab_bar, touch.tab_bar, "tab bar compact");
        assert_eq!(
            compact.chip,
            ChipStyle::new(24.0, 9.0, 6.0, 12.0).with_fill(ColorRole::Surface)
        );
        assert_eq!(compact.top_bar, TopBarStyle::new(48.0, 48.0, 28.0, 28.0));
        assert_eq!(compact.search, touch.search);
    }
}

#[test]
fn style_constructors_set_every_field() {
    let list = ListStyle::new(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0);
    assert_eq!(
        (
            list.one_line_height,
            list.two_line_height,
            list.row_padding,
            list.leading_size,
            list.avatar_size,
            list.separator_inset,
            list.section_gap
        ),
        (1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0)
    );
    let list = list.with_leading_gap(9.0).with_tile(3.0, None);
    assert_eq!(
        (list.leading_gap, list.tile_radius, list.tile_line),
        (9.0, 3.0, None)
    );
    let bar = TabBarStyle::new(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0)
        .with_label_in_pill()
        .with_label(10.0, 600)
        .with_pill_role(ColorRole::Fill);
    assert_eq!(
        (bar.height, bar.item_width, bar.pill_width, bar.pill_height),
        (1.0, 2.0, 3.0, 4.0)
    );
    assert_eq!(
        (bar.icon_size, bar.bottom_inset, bar.side_inset),
        (5.0, 6.0, 7.0)
    );
    assert_eq!(
        (bar.label_in_pill, bar.label_size, bar.label_weight),
        (true, 10.0, 600)
    );
    assert_eq!(bar.pill_role, ColorRole::Fill);
    let chip = ChipStyle::new(1.0, 2.0, 3.0, 4.0).with_fill(ColorRole::Fill);
    assert_eq!(
        (chip.height, chip.padding, chip.gap, chip.label_size),
        (1.0, 2.0, 3.0, 4.0)
    );
    assert_eq!(chip.fill, ColorRole::Fill);
    let top = TopBarStyle::new(1.0, 2.0, 3.0, 4.0);
    assert_eq!(
        (
            top.height,
            top.large_height,
            top.button_size,
            top.title_inset
        ),
        (1.0, 2.0, 3.0, 4.0)
    );
    let search = SearchStyle::new(true, ColorRole::Fill, None);
    assert_eq!(
        (search.capsule, search.fill, search.border),
        (true, ColorRole::Fill, None)
    );
    let shadow = ShadowStyle::new(2.0, 3.0, Rgba(1, 2, 3, 4));
    let knob = SwitchStyle::new(1.0, 2.0, 3.0, 4.0, 5.0, shadow);
    assert_eq!(
        (
            knob.track_width,
            knob.track_height,
            knob.knob_width,
            knob.knob_inset,
            knob.press_widen
        ),
        (1.0, 2.0, 3.0, 4.0, 5.0)
    );
    assert_eq!(knob.knob_shadow, shadow);
}

#[test]
fn controls_set_each_new_style_by_its_with_copy() {
    let base = soft(false, Density::Touch).controls;
    let switch = SwitchStyle::new(1.0, 2.0, 3.0, 4.0, 5.0, SOFT_KNOB_SHADOW);
    let list = ListStyle::new(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0);
    let bar = TabBarStyle::new(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0);
    let chip = ChipStyle::new(1.0, 2.0, 3.0, 4.0);
    let top = TopBarStyle::new(1.0, 2.0, 3.0, 4.0);
    let search = SearchStyle::new(true, ColorRole::Fill, None);
    let all = base
        .with_switch(switch)
        .with_list(list)
        .with_tab_bar(bar)
        .with_chip(chip)
        .with_top_bar(top)
        .with_search(search);
    assert_eq!(
        (
            all.switch,
            all.list,
            all.tab_bar,
            all.chip,
            all.top_bar,
            all.search
        ),
        (switch, list, bar, chip, top, search)
    );
    // Each copy changes its own field and nothing else.
    assert_eq!(all.with_switch(base.switch).list, list);
    assert_eq!(all.with_list(base.list).switch, switch);
    assert_eq!(all.with_search(base.search).top_bar, top);
}

// ---- the checkbox, the radio and the slider ----

/// The slider's fields beyond its three sizes: the thumb's width, the slider's height (0 is the
/// look's target), the track's role past the thumb, the thumb's role and its shadow.
fn slider_extras(s: &SliderStyle) -> (f32, f32, ColorRole, ColorRole, Option<ShadowStyle>) {
    (
        s.thumb_width,
        s.height,
        s.track_role,
        s.thumb_role,
        s.thumb_shadow,
    )
}

#[test]
fn soft_choice_tokens_match_the_design() {
    for dark in [false, true] {
        let touch = soft(dark, Density::Touch).controls;
        // 9.6.3 and 9.6.9: a 20 dp box of radius 6 in a 48 dp target; 9.6.6: a 1.5 dp border. The
        // 2 dp between the box and its mark is proposed: the design gives none.
        assert_eq!(touch.checkbox, CheckboxStyle::new(20.0, 6.0, 1.5, 2.0));
        assert_eq!(touch.min_target, 48.0, "the target the box sits in");
        // 9.6.9 and 9.6.6: a 20 dp ring of 1.5 dp. The 8 dp centre is proposed: the design says "a
        // white centre" with no size.
        assert_eq!(touch.radio, RadioStyle::new(20.0, 1.5, 8.0));
        // 9.6.5: the checkbox and radio border is zinc 500, Soft's `FieldBorder`.
        let borders = (touch.checkbox.border_role, touch.radio.border_role);
        assert_eq!(borders, (ColorRole::FieldBorder, ColorRole::FieldBorder));
        // Proposed for the maintainer's eye (the design draws no slider): a 4 dp track, a 20 dp
        // thumb that is 24 while pressed, as tall as the 48 dp target; the track past the thumb
        // in `FillPressed`, the thumb in `ControlAccent` with no shadow.
        let slider = touch.slider;
        assert_eq!(
            (
                slider.track_height,
                slider.thumb_height,
                slider.thumb_pressed_height
            ),
            (4.0, 20.0, 24.0)
        );
        assert_eq!(
            slider_extras(&slider),
            (
                20.0,
                0.0,
                ColorRole::FillPressed,
                ColorRole::ControlAccent,
                None
            )
        );

        let compact = soft(dark, Density::Compact).controls;
        // 9.6.3 and 9.6.9: a 16 dp box of radius 4 in a 24 dp target, the same border and mark
        // inset (proposed).
        assert_eq!(compact.checkbox, CheckboxStyle::new(16.0, 4.0, 1.5, 2.0));
        assert_eq!(compact.min_target, 24.0, "the target the box sits in");
        // 9.6.9: a 16 dp ring; the 6 dp centre is proposed.
        assert_eq!(compact.radio, RadioStyle::new(16.0, 1.5, 6.0));
        let borders = (compact.checkbox.border_role, compact.radio.border_role);
        assert_eq!(borders, (ColorRole::FieldBorder, ColorRole::FieldBorder));
        // Proposed: a 4 dp track, a 14 dp thumb that is 16 while pressed, as tall as the 24 dp
        // target.
        let slider = compact.slider;
        assert_eq!(
            (
                slider.track_height,
                slider.thumb_height,
                slider.thumb_pressed_height
            ),
            (4.0, 14.0, 16.0)
        );
        assert_eq!(
            slider_extras(&slider),
            (
                14.0,
                0.0,
                ColorRole::FillPressed,
                ColorRole::ControlAccent,
                None
            )
        );
    }
}

#[test]
fn choice_styles_set_every_field() {
    let box_style = CheckboxStyle::new(1.0, 2.0, 3.0, 4.0);
    assert_eq!(
        (
            box_style.box_size,
            box_style.radius,
            box_style.line_width,
            box_style.mark_inset
        ),
        (1.0, 2.0, 3.0, 4.0)
    );
    let radio = RadioStyle::new(1.0, 2.0, 3.0);
    assert_eq!(
        (radio.size, radio.line_width, radio.dot_size),
        (1.0, 2.0, 3.0)
    );
    assert_eq!(
        (box_style.border_role, radio.border_role),
        (ColorRole::FieldBorder, ColorRole::FieldBorder),
        "an empty box and ring have the field's border"
    );
    let box_style = box_style.with_border_role(ColorRole::OnSurfaceMuted);
    let radio = radio.with_border_role(ColorRole::Icon);
    assert_eq!(
        (box_style.border_role, radio.border_role),
        (ColorRole::OnSurfaceMuted, ColorRole::Icon)
    );
    assert_eq!(box_style.box_size, 1.0, "the copy keeps the sizes");
    assert_eq!(radio.dot_size, 3.0, "the copy keeps the sizes");
    let shadow = ShadowStyle::new(2.0, 3.0, Rgba(1, 2, 3, 4));
    let slider = SliderStyle::new(1.0, 2.0, 3.0);
    assert_eq!(
        (
            slider.track_height,
            slider.thumb_height,
            slider.thumb_pressed_height
        ),
        (1.0, 2.0, 3.0)
    );
    assert_eq!(
        slider_extras(&slider),
        (
            2.0,
            0.0,
            ColorRole::FillPressed,
            ColorRole::ControlAccent,
            None
        ),
        "a disc as tall as the target, in the accent, on a pressed fill"
    );
    let set = slider
        .with_thumb_width(5.0)
        .with_height(6.0)
        .with_track_role(ColorRole::Fill)
        .with_thumb(ColorRole::SwitchKnob, Some(shadow));
    assert_eq!(
        slider_extras(&set),
        (
            5.0,
            6.0,
            ColorRole::Fill,
            ColorRole::SwitchKnob,
            Some(shadow)
        )
    );

    let base = soft(false, Density::Touch).controls;
    let all = base
        .with_checkbox(box_style)
        .with_radio(radio)
        .with_slider(set);
    assert_eq!(
        (all.checkbox, all.radio, all.slider),
        (box_style, radio, set)
    );
    // Each copy changes its own field and nothing else.
    assert_eq!(all.with_checkbox(base.checkbox).radio, radio);
    assert_eq!(all.with_radio(base.radio).slider, set);
    assert_eq!(all.with_slider(base.slider).checkbox, box_style);
    assert_eq!(all.with_slider(base.slider).switch, base.switch);
}

#[test]
fn choice_marks_meet_three_to_one() {
    // 9.6.5: the checkbox and radio border on Surface 4.83 and 3.67, the accent on controls on
    // Surface 6.29 and 3.97; the white mark on the accent is a symbol, so 3:1 holds it too. The
    // slider's thumb and the track up to it are the accent on controls.
    for (dark, name) in [(false, "light"), (true, "dark")] {
        for density in [Density::Touch, Density::Compact] {
            let theme = soft(dark, density);
            let (c, k) = (theme.colors, theme.controls);
            let pairs = [
                ("border/surface", c.get(k.checkbox.border_role), c.surface),
                ("border/page", c.get(k.checkbox.border_role), c.background),
                ("ring/surface", c.get(k.radio.border_role), c.surface),
                ("ring/page", c.get(k.radio.border_role), c.background),
                ("accent/surface", c.control_accent, c.surface),
                ("accent/page", c.control_accent, c.background),
                ("mark/accent", c.switch_knob, c.control_accent),
            ];
            for (pair, a, b) in pairs {
                let ratio = contrast(a, b);
                assert!(ratio >= 3.0, "{name} {density:?} {pair}: {ratio:.2}");
            }
        }
    }
}

// ---- type ----

/// Size, line height in dp and weight of a style.
fn triple(style: TypeStyle) -> (f32, f32, u16) {
    (
        style.size,
        (style.size * style.line_height).round(),
        style.weight,
    )
}

#[test]
fn soft_display_and_number_match_the_design() {
    // 9.6.1: Display 28 / 34 and Number 32 / 36 at `Touch`; both 22 / 28 at `Compact`; weight 600.
    for dark in [false, true] {
        let touch = soft(dark, Density::Touch).type_scale;
        assert_eq!(triple(touch.get(TypeRole::Display)), (28.0, 34.0, 600));
        assert_eq!(triple(touch.get(TypeRole::Number)), (32.0, 36.0, 600));
        let compact = soft(dark, Density::Compact).type_scale;
        assert_eq!(triple(compact.get(TypeRole::Display)), (22.0, 28.0, 600));
        assert_eq!(triple(compact.get(TypeRole::Number)), (22.0, 28.0, 600));
    }
}

#[test]
fn a_scale_from_new_gives_display_and_number_the_title_style() {
    let title = TypeStyle::new(20.0, 1.5).with_weight(700);
    let body = TypeStyle::new(10.0, 1.2);
    let scale = TypeScale::new(title, body, body, body, body);
    assert_eq!(scale.display, title);
    assert_eq!(scale.number, title);
    let big = TypeStyle::new(40.0, 1.1);
    let set = scale
        .with_display(big)
        .with_number(TypeStyle::new(30.0, 1.0));
    assert_eq!(set.get(TypeRole::Display), big);
    assert_eq!(set.get(TypeRole::Number), TypeStyle::new(30.0, 1.0));
    assert_eq!(set.get(TypeRole::Title), title, "the other roles stay");
}

fn display_and_number_app() -> TestApp {
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    TestApp::from_config(config, || {
        column((
            text("Gallery").style(TypeRole::Display),
            text("42").style(TypeRole::Number),
        ))
    })
}

/// The node that says `words` as its label or its value: its role and its height in dp.
fn node_saying(app: &mut TestApp, words: &str) -> (Role, f64) {
    let tree = app.tree();
    let (_, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(words) || n.value() == Some(words))
        .unwrap_or_else(|| panic!("no node says {words:?}"));
    let b = node.bounds().expect("a painted box");
    (node.role(), b.y1 - b.y0)
}

#[test]
fn display_text_is_a_heading() {
    let mut app = display_and_number_app();
    assert_eq!(
        node_saying(&mut app, "Gallery").0,
        Role::Heading,
        "as Title is"
    );
    assert_ne!(
        node_saying(&mut app, "42").0,
        Role::Heading,
        "Number is a plain figure"
    );
}

#[test]
fn new_type_roles_follow_font_scale() {
    let mut app = display_and_number_app();
    let (display, number) = (
        node_saying(&mut app, "Gallery").1,
        node_saying(&mut app, "42").1,
    );
    app.app_mut().set_font_scale(2.0);
    app.frame();
    assert!(
        node_saying(&mut app, "Gallery").1 > display,
        "Display grows with the font scale"
    );
    assert!(
        node_saying(&mut app, "42").1 > number,
        "Number grows with the font scale"
    );
}

// ---- contrast ----

#[test]
fn new_text_pairs_meet_aa_contrast() {
    for (dark, name) in [(false, "light"), (true, "dark")] {
        let c = soft(dark, Density::Touch).colors;
        let ratio = contrast(c.on_chip_on, c.chip_on);
        assert!(ratio >= 4.5, "{name} chip label: {ratio:.2}");
        // 9.6.5: accent text on its tint is 5.58:1 and 5.00:1.
        let tint = over(c.accent_tint, c.surface);
        let ratio = contrast(c.primary, tint);
        let want = if dark { 5.00 } else { 5.58 };
        assert!(
            (ratio - want).abs() < 0.02,
            "{name} accent text on tint: {ratio:.2}"
        );
        let ratio = contrast(c.on_surface, tint);
        assert!(ratio >= 4.5, "{name} text on the selected row: {ratio:.2}");
        let ratio = contrast(c.on_surface, over(c.accent_tint_strong, c.surface));
        assert!(ratio >= 4.5, "{name} text on the strong tint: {ratio:.2}");
        let ratio = contrast(c.on_surface, c.fill_pressed);
        assert!(ratio >= 4.5, "{name} text on a pressed row: {ratio:.2}");
        let ratio = contrast(c.icon, c.surface);
        assert!(ratio >= 4.5, "{name} icon on the surface: {ratio:.2}");
    }
}

#[test]
fn tile_symbols_meet_their_recorded_ratios() {
    // Soft's tiles are `Fill` with the `Icon` colour whatever the role: 4.5:1 and more.
    for (dark, name) in [(false, "light"), (true, "dark")] {
        let c = soft(dark, Density::Touch).colors;
        for role in [
            ColorRole::TileBlue,
            ColorRole::TileOrange,
            ColorRole::TilePurple,
            ColorRole::TileIndigo,
            ColorRole::TileGreen,
        ] {
            let ratio = contrast(c.on_tile, c.get(role));
            assert!(ratio >= 4.5, "{name} {role:?}: {ratio:.2}");
        }
    }
}

#[test]
fn soft_tiles_are_neutral_whatever_the_role() {
    for dark in [false, true] {
        for density in [Density::Touch, Density::Compact] {
            let c = soft(dark, density).colors;
            for role in [
                ColorRole::TileBlue,
                ColorRole::TileOrange,
                ColorRole::TilePurple,
                ColorRole::TileIndigo,
                ColorRole::TileGreen,
            ] {
                assert_eq!(c.get(role), c.fill, "dark {dark} {density:?} {role:?}");
            }
            assert_eq!(c.on_tile, c.icon);
        }
    }
}

#[test]
fn the_switch_knob_reads_on_every_track() {
    // 9.6.5: the white knob on the off track is 4.83:1 in both themes, on the hovered one 7.73:1
    // in light and 2.56:1 in dark. The dark hovered pair is the design's one exception: the
    // pointer state of a moment on `Compact`, where the knob keeps its own shadow.
    for (dark, name) in [(false, "light"), (true, "dark")] {
        let c = soft(dark, Density::Touch).colors;
        assert!(contrast(c.switch_knob, c.switch_off) >= 4.8, "{name} off");
        assert!(
            contrast(c.switch_knob, c.control_accent) >= 4.4,
            "{name} on"
        );
        let hover = contrast(c.switch_knob, c.switch_off_hover);
        if dark {
            assert!(
                (hover - 2.56).abs() < 0.02,
                "dark hovered off track: {hover:.2}"
            );
        } else {
            assert!(hover >= 7.7, "light hovered off track: {hover:.2}");
        }
    }
}

// ---- roles ----

#[test]
fn every_new_role_is_read_and_set_by_its_name() {
    let base = soft(false, Density::Touch).colors;
    let marker = Rgba(1, 2, 3, 255);
    for (role, _, _) in NEW_ROLES {
        let changed = base.with_role(role, marker);
        assert_eq!(changed.get(role), marker, "{role:?}");
        assert_eq!(
            changed.with_role(role, base.get(role)),
            base,
            "{role:?} puts back"
        );
    }
}

#[test]
fn the_accent_drives_the_soft_control_roles() {
    let accent = Accent::new(Rgba(0, 120, 60, 255), Rgba(120, 240, 180, 255));
    for dark in [false, true] {
        let c = SOFT
            .with_accent(accent)
            .theme(LookInput::new(dark, Density::Touch, false, false, false))
            .colors;
        let color = if dark { accent.dark } else { accent.light };
        let Rgba(r, g, b, _) = color;
        assert_eq!(c.control_accent, color, "dark {dark}");
        assert_eq!(c.switch_on, color);
        let (weak, strong) = if dark { (31, 51) } else { (20, 36) };
        assert_eq!(c.accent_tint, Rgba(r, g, b, weak));
        assert_eq!(c.accent_tint_strong, Rgba(r, g, b, strong));
        // The chip, the off track and the tiles stay neutral.
        let plain = soft(dark, Density::Touch).colors;
        for role in [ColorRole::ChipOn, ColorRole::SwitchOff, ColorRole::TileBlue] {
            assert_eq!(c.get(role), plain.get(role), "{role:?}");
        }
    }
}

// ---- what existed before must not move ----

/// The old roles, in the order the tables list them.
const OLD_ROLES: [ColorRole; 24] = [
    ColorRole::Background,
    ColorRole::Surface,
    ColorRole::SurfacePressed,
    ColorRole::OnSurface,
    ColorRole::OnSurfaceMuted,
    ColorRole::Primary,
    ColorRole::OnPrimary,
    ColorRole::PrimaryPressed,
    ColorRole::Outline,
    ColorRole::Danger,
    ColorRole::Scrim,
    ColorRole::Separator,
    ColorRole::Fill,
    ColorRole::Hover,
    ColorRole::Focus,
    ColorRole::PrimaryFill,
    ColorRole::FieldBorder,
    ColorRole::DangerFill,
    ColorRole::DangerHover,
    ColorRole::DangerPressed,
    ColorRole::OnDanger,
    ColorRole::SegmentTrack,
    ColorRole::SegmentThumb,
    ColorRole::OnSegmentTrack,
];

fn assert_old_colors(colors: &Colors, table: &[Rgba; 24], what: &str) {
    for (role, want) in OLD_ROLES.into_iter().zip(table) {
        assert_eq!(colors.get(role), *want, "{what} {role:?}");
    }
}

/// The fields `Controls` had before the six styles, as a tuple.
type OldControls = (
    [f32; 7],
    bool,
    ButtonShape,
    ToggleShape,
    ColorRole,
    SegmentedStyle,
);

fn old_controls(c: &Controls) -> OldControls {
    (
        [
            c.min_target,
            c.control_height,
            c.row_height,
            c.border_width,
            c.separator_width,
            c.focus_ring_width,
            c.focus_ring_offset,
        ],
        c.focus_ring_gap,
        c.button_shape,
        c.toggle_shape,
        c.tonal_fill,
        c.segmented,
    )
}

/// The six styles `Controls` had before the checkbox, the radio and the slider.
type OldStyles = (
    SwitchStyle,
    ListStyle,
    TabBarStyle,
    ChipStyle,
    TopBarStyle,
    SearchStyle,
);

fn old_styles(c: &Controls) -> OldStyles {
    (c.switch, c.list, c.tab_bar, c.chip, c.top_bar, c.search)
}

/// Their values at HEAD before the choice tokens.
fn old_style_values(compact: bool) -> OldStyles {
    let line = Some((1.0, ColorRole::Separator));
    let tab_bar = TabBarStyle::new(80.0, 72.0, 56.0, 30.0, 22.0, 0.0, 0.0);
    let search = SearchStyle::new(false, ColorRole::Surface, Some(ColorRole::FieldBorder));
    if compact {
        (
            SwitchStyle::new(32.0, 18.0, 14.0, 2.0, 4.0, SOFT_KNOB_SHADOW),
            ListStyle::new(32.0, 44.0, 10.0, 22.0, 22.0, 10.0, 16.0)
                .with_leading_gap(10.0)
                .with_tile(6.0, line),
            tab_bar,
            ChipStyle::new(24.0, 9.0, 6.0, 12.0),
            TopBarStyle::new(48.0, 48.0, 28.0, 28.0),
            search,
        )
    } else {
        (
            SwitchStyle::new(44.0, 26.0, 22.0, 2.0, 4.0, SOFT_KNOB_SHADOW),
            ListStyle::new(56.0, 68.0, 16.0, 32.0, 40.0, 16.0, 24.0)
                .with_leading_gap(12.0)
                .with_tile(9.0, line),
            tab_bar,
            ChipStyle::new(32.0, 12.0, 8.0, 14.0),
            TopBarStyle::new(64.0, 64.0, 40.0, 20.0),
            search,
        )
    }
}

#[test]
fn existing_tokens_do_not_move() {
    let line = Some((1.0, ColorRole::Separator));
    let touch_segmented =
        SegmentedStyle::new(42.0, 3.0, 2.0, 14.0).with_track_line(1.0, ColorRole::Separator);
    let compact_segmented =
        SegmentedStyle::new(30.0, 2.0, 2.0, 10.0).with_track_line(1.0, ColorRole::Separator);
    assert_eq!(line, touch_segmented.track_line);
    for (dark, table, tonal, name) in [
        (false, &SOFT_LIGHT, ColorRole::Surface, "light"),
        (true, &SOFT_DARK, ColorRole::Fill, "dark"),
    ] {
        let touch = soft(dark, Density::Touch);
        assert_old_colors(&touch.colors, table, name);
        assert_eq!(
            old_controls(&touch.controls),
            (
                [48.0, 44.0, 56.0, 1.0, 1.0, 2.0, 2.0],
                true,
                ButtonShape::Rounded(12.0),
                ToggleShape::Track,
                tonal,
                touch_segmented
            ),
            "{name} touch controls"
        );
        let compact = soft(dark, Density::Compact);
        // One role moved at `Compact`: `Hover` is `SurfacePressed` at 0.6 there since the widgets
        // draw it (`the_compact_hover_is_weaker_than_a_press` in `soft.rs`); it was opaque.
        let hover = compact.colors.surface_pressed;
        assert_eq!(compact.colors.hover, rgba(hover.0, hover.1, hover.2, 153));
        let unmoved = compact.colors.with_role(ColorRole::Hover, hover);
        assert_old_colors(&unmoved, table, name);
        assert_eq!(
            old_controls(&compact.controls),
            (
                [24.0, 32.0, 32.0, 1.0, 1.0, 2.0, 2.0],
                true,
                ButtonShape::Rounded(8.0),
                ToggleShape::Track,
                tonal,
                compact_segmented
            ),
            "{name} compact controls"
        );
        assert_eq!(
            old_styles(&touch.controls),
            old_style_values(false),
            "{name} touch styles"
        );
        assert_eq!(
            old_styles(&compact.controls),
            old_style_values(true),
            "{name} compact styles"
        );
        let old_types = |t: &crate::Theme| {
            [
                TypeRole::Title,
                TypeRole::Headline,
                TypeRole::Body,
                TypeRole::Label,
                TypeRole::Caption,
            ]
            .map(|role| triple(t.type_scale.get(role)))
        };
        assert_eq!(
            old_types(&touch),
            [
                (20.0, 26.0, 600),
                (16.0, 22.0, 600),
                (16.0, 24.0, 400),
                (15.0, 20.0, 500),
                (13.0, 18.0, 400)
            ]
        );
        assert_eq!(
            old_types(&compact),
            [
                (15.0, 20.0, 600),
                (13.0, 18.0, 600),
                (13.0, 20.0, 400),
                (13.0, 18.0, 500),
                (12.0, 16.0, 400)
            ]
        );
    }
}

// Soft's old roles at HEAD before the control tokens, from a dump of the look.
const SOFT_LIGHT: [Rgba; 24] = [
    Rgba(250, 250, 250, 255),
    Rgba(255, 255, 255, 255),
    Rgba(244, 244, 245, 255),
    Rgba(24, 24, 27, 255),
    Rgba(113, 113, 122, 255),
    Rgba(79, 70, 229, 255),
    Rgba(255, 255, 255, 255),
    Rgba(55, 48, 163, 255),
    Rgba(212, 212, 216, 255),
    Rgba(220, 38, 38, 255),
    Rgba(9, 9, 11, 102),
    Rgba(228, 228, 231, 255),
    Rgba(244, 244, 245, 255),
    Rgba(244, 244, 245, 255),
    Rgba(99, 102, 241, 255),
    Rgba(79, 70, 229, 255),
    Rgba(113, 113, 122, 255),
    Rgba(220, 38, 38, 255),
    Rgba(185, 28, 28, 255),
    Rgba(153, 27, 27, 255),
    Rgba(255, 255, 255, 255),
    Rgba(244, 244, 245, 255),
    Rgba(255, 255, 255, 255),
    Rgba(82, 82, 91, 255),
];

const SOFT_DARK: [Rgba; 24] = [
    Rgba(9, 9, 11, 255),
    Rgba(24, 24, 27, 255),
    Rgba(39, 39, 42, 255),
    Rgba(250, 250, 250, 255),
    Rgba(161, 161, 170, 255),
    Rgba(129, 140, 248, 255),
    Rgba(255, 255, 255, 255),
    Rgba(67, 56, 202, 255),
    Rgba(63, 63, 70, 255),
    Rgba(248, 113, 113, 255),
    Rgba(0, 0, 0, 153),
    Rgba(39, 39, 42, 255),
    Rgba(39, 39, 42, 255),
    Rgba(39, 39, 42, 255),
    Rgba(129, 140, 248, 255),
    Rgba(79, 70, 229, 255),
    Rgba(113, 113, 122, 255),
    Rgba(220, 38, 38, 255),
    Rgba(185, 28, 28, 255),
    Rgba(153, 27, 27, 255),
    Rgba(255, 255, 255, 255),
    Rgba(9, 9, 11, 255),
    Rgba(39, 39, 42, 255),
    Rgba(161, 161, 170, 255),
];
