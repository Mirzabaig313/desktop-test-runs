# `framebind-widgets` reference

`framebind-widgets` holds the theme tokens and the stock widgets of the framework: text, flex
containers and cards, buttons, text fields and secret fields, scroll views, the virtual list,
swipe rows, the segmented control, the switch and the switch row, the tab bar, the sidebar, the navigator, the scaffold, icons and icon buttons, the spinner, the progress bar, the dialog
and the snackbar. It depends only on `framebind-core` and contains no `unsafe` code.

Terms used on this page:

| Term | Meaning |
| --- | --- |
| dp | Density-independent pixel. Every length on this page is in dp unless it says otherwise. |
| view | A value that implements `framebind_core::View`: it builds elements once, in `View::build`. |
| binding | A closure that `framebind-core` runs again when a signal it read changes (`bind_layout`, `bind_visual`, the style closure of `cx.text`). |
| role | A named theme token: a `ColorRole` or a `TypeRole`. Widgets take roles for colours and type, never raw colours or type sizes; lengths in dp are plain numbers (`Flex::padding`, `gap`, `radius`, `Icon::size`, `Spinner::size`). |
| `Env` | The host state every view can read through `cx.env()`: `dark`, `font_scale`, `focus`, `safe_area`, `foreground`, `power_saving` and more (see `docs/reference/framebind-core.md`). |
| font scale | The user's system text size, `Env.font_scale`. Text scales with it; icons and spinners do not. |
| bold text | The user's system weight adjustment (+300 with Android's bold text setting); `framebind-core` adds it to every text's weight. |

How widgets work, in four rules:

1. Each widget is a free function that returns a builder struct (`button(..)` returns
   `Button`). Option methods take `self` and return `Self`, so you chain them. The struct
   implements `View`; you pass it where a view goes.
2. A widget is built once. Text and labels take a [`TextValue`](#textvalue): a fixed
   `&'static str` or `String`, or a closure (`impl Fn() -> String`) that the widget runs
   inside a binding, so the text follows any signal the closure reads, with no rebuild.
3. Colours are resolved inside bindings from a [`ThemeSource`](#looks-set_look-and-themesource),
   which reads the installed look, `Env.dark`, `Env.density`, `Env.reduce_transparency`,
   `Env.increase_contrast`, `Env.power_saving`, `Env.window_active`, `Env.window_focused` and
   `Env.backdrop_blur_available`. A change of any of them that makes a different theme repaints
   every widget; nothing is rebuilt.
4. At rest no widget asks for frames (`the_widgets_ask_for_nothing_at_rest` in
   `src/tests/at_rest.rs`). Only a pressed state, a running spring, a blinking caret
   (on a 500 ms timer), a spinner or an indeterminate progress bar asks for them.

All items below are re-exported at the crate root (`use framebind_widgets::{button, card, ...}`),
except the icon constants, which live in the public module `framebind_widgets::icons`.

## Theme

The default look is Soft: its tokens are a pair of sets, one light and one dark, at each density
(see "The Soft look" below). Text pairs meet WCAG AA (4.5:1) except the ones that section names;
`src/tests/soft.rs` computes the ratios. An app installs another look with
[`set_look`](#looks-set_look-and-themesource).

### `default_theme`

```rust
pub fn default_theme(dark: bool) -> Theme
```

Returns the default look's full token set (Soft's) for the light (`false`) or dark (`true`)
theme, at the touch density, with no accent of the app's and no display setting asked for. It
leaves out the installed look, the density, a [`theme_override`](#theme_override) and the
stronger-contrast setting, so it is for a test or a painter with no element tree. A widget reads
`theme_source(cx).get()` instead (see [Looks](#looks-set_look-and-themesource)), inside a binding,
so the binding runs again when the theme changes.

```rust
// From examples/widget-pack/src/meter.rs, shortened: a custom widget painting with theme roles.
let source = theme_source(cx);
let bar = cx.canvas(bar_style, move |p| {
    let colors = source.get().colors;
    let (w, h) = p.size();
    p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [h / 2.0; 4], colors.outline);
});
```

**Customising the theme.** Every widget reads the theme of the installed look, so a `Theme` value
you hold changes nothing on screen unless a [`Look`](#looks-set_look-and-themesource) returns it.
`Theme` and its parts are `#[non_exhaustive]`: outside the crate you cannot build them with a
struct literal. Build them with their `const fn` constructors (`TypeStyle::new(size,
line_height)` and `with_weight(weight)`, `TypeScale::new(title, headline, body, label,
caption)`, `Space::new(xs, s, m, l, xl)`, `Radius::new(s, m, l, full)`, `Theme::new(colors,
type_scale, space, radius)` and its copies `with_controls`, `with_materials` and `with_levels`), change one
colour with `Colors::with_role(role, color)`, or copy one from `default_theme(..)` and change its public
fields.

### `Theme`

```rust
#[non_exhaustive]
pub struct Theme {
    pub colors: Colors, pub type_scale: TypeScale, pub space: Space, pub radius: Radius,
    pub controls: Controls, pub materials: Materials, pub levels: Levels,
}
```

| Field | Type | Value |
| --- | --- | --- |
| `colors` | `Colors` | One colour per `ColorRole`, light or dark. |
| `type_scale` | `TypeScale` | One text style per `TypeRole`; the same in both themes, and smaller at `Density::Compact`. |
| `space` | `Space` | The spacing steps, `SPACE`. |
| `radius` | `Radius` | The corner radii, `RADIUS`. |
| `controls` | `Controls` | The sizes and shapes of controls: `TOUCH_CONTROLS` in the default look at `Touch`. |
| `materials` | `Materials` | What each `MaterialRole` is made of: a solid `Surface` for every role, but `Chrome` for the sidebar, and `Fill` for the sheet in the dark theme, in the default look. |
| `levels` | `Levels` | The corner radius, line and shadow of a card, a menu, a snackbar and a dialog: `Levels::standard(dark)` in the default look. |

`Theme` is `Clone`, `Copy`, `Debug`, `PartialEq`.

`Theme::new(colors, type_scale, space, radius)` gives `TOUCH_CONTROLS`, the default solid
materials and the light theme's `Levels::standard(false)`, because the constructor does not know which theme
it builds. A look that makes a dark theme from `Theme::new` sets `with_levels(Levels::standard(true))`
for the deeper shadow and the dark line, and `with_controls` for the dark theme's tonal fill;
`default_theme(dark)` and the default look do.

### `Level` and `Levels`

```rust
#[non_exhaustive]
pub struct Level { pub radius: f32, pub line: Option<(f32, ColorRole)>, pub shadow: Option<ShadowStyle> }
#[non_exhaustive]
pub struct Levels { pub card: Level, pub raised: Level, pub snackbar: Level, pub overlay: Level, pub lift: Level }
```

`Level::new(radius)` has no line and no shadow; `with_line(width, role)` and `with_shadow(style)`
copy it with one part set. `Levels::new(card, raised, snackbar, overlay)` and
`Levels::standard(dark)`, the default look's at `Touch`: `card` 16 dp with a 1 dp `Separator` line
and no shadow, `raised` 12 dp with a 1 dp line (`Separator` in light, `Outline` in dark) and the
menu's shadow (6 dp down, sigma 10), `snackbar` 12 dp with that shadow and no line, and `overlay` 20 dp with a
line and a deeper shadow (6 dp down, sigma 10 for the menu; 20 dp down, sigma 24 for the dialog).
`lift` is the small lift of a control that rests on a surface; the segmented thumb reads its line
and shadow, and its radius is the widget's own (0). `Levels::new` sets it to a level with no line
and no shadow, and `with_lift` copies the levels with it set; the default look's is a 1 dp line (the
`raised` line's role) and a shadow 1 dp down, sigma 1, zinc 950 at 0.06 (black at 0.40 in dark).
A line replaces the border of the surface's material. The widgets read them:

| Field | Read by |
| --- | --- |
| `card` | `card` |
| `raised` | a text field's selection menu and a swiped row's context sheet |
| `snackbar` | the snackbar's bar; it keeps its `OnSurface` fill in every look |
| `overlay` | the dialog's card, and the island's shape and its end radius |
| `lift` | the segmented control's thumb |

A card draws the `Card` material, a menu, a swiped row's sheet and a dialog the `Sheet` material, as
the fill, with the level's radius, line and shadow.

### `ColorRole` and `Colors`

```rust
#[non_exhaustive]
pub enum ColorRole { Background, Surface, SurfacePressed, OnSurface, OnSurfaceMuted, Primary, OnPrimary, PrimaryPressed, Outline, Danger, Scrim, Separator, Fill, Hover, Focus, PrimaryFill, FieldBorder, DangerFill, DangerHover, DangerPressed, OnDanger, SegmentTrack, SegmentThumb, OnSegmentTrack, ControlAccent, SwitchOn, SwitchOff, SwitchOffHover, SwitchKnob, TileBlue, TileOrange, TilePurple, TileIndigo, TileGreen, OnTile, FieldBorderHover, AccentTint, AccentTintStrong, OnSurfaceFaint, Icon, ChipOn, OnChipOn, FillPressed, DangerContainer, OnDangerContainer, Chrome, OnChrome, OnChromeMuted, SidebarSelected, OnSidebarSelected, SidebarIcon }

#[non_exhaustive]
pub struct Colors { pub background: Rgba, pub surface: Rgba, /* one field per role */ }

impl Colors {
    pub fn get(&self, role: ColorRole) -> Rgba
    pub const fn with_role(self, role: ColorRole, color: Rgba) -> Self
}
```

`ColorRole` names a colour; `Colors` holds one `Rgba` per role; `Colors::get` maps a role to
its field. `Rgba` is straight (not premultiplied) sRGB, 8 bits per channel, alpha last.
`ColorRole` is `#[non_exhaustive]`: a `match` on it outside the crate needs a `_` arm.

| `ColorRole` variant | `Colors` field | Use | Light | Dark |
| --- | --- | --- | --- | --- |
| `Background` | `background` | The screen behind everything. | `Rgba(250, 250, 250, 255)` `#FAFAFA` | `Rgba(9, 9, 11, 255)` `#09090B` |
| `Surface` | `surface` | Cards, fields and other raised areas. | `Rgba(255, 255, 255, 255)` `#FFFFFF` | `Rgba(24, 24, 27, 255)` `#18181B` |
| `SurfacePressed` | `surface_pressed` | A surface while pressed. | `Rgba(244, 244, 245, 255)` `#F4F4F5` | `Rgba(39, 39, 42, 255)` `#27272A` |
| `OnSurface` | `on_surface` | Text and icons on a surface or the background. | `Rgba(24, 24, 27, 255)` `#18181B` | `Rgba(250, 250, 250, 255)` `#FAFAFA` |
| `OnSurfaceMuted` | `on_surface_muted` | Hints, captions, placeholders. | `Rgba(113, 113, 122, 255)` `#71717A` | `Rgba(161, 161, 170, 255)` `#A1A1AA` |
| `Primary` | `primary` | The accent as text and the caret, progress fills. | `Rgba(79, 70, 229, 255)` `#4F46E5` | `Rgba(129, 140, 248, 255)` `#818CF8` |
| `OnPrimary` | `on_primary` | Text and icons on `PrimaryFill`. Under an app's accent, in Soft and in Glass, `on_accent` of the accent: white where white reaches 4.5:1 on it, black otherwise. | `Rgba(255, 255, 255, 255)` `#FFFFFF` | `Rgba(255, 255, 255, 255)` `#FFFFFF` |
| `PrimaryPressed` | `primary_pressed` | The filled button while pressed. Under an app's accent Soft and Glass take `pressed_accent` of the accent: the accent moved a quarter of the way away from its label (toward black under a white label, toward white under a black one), so the label keeps 4.5:1 on it. | `Rgba(55, 48, 163, 255)` `#3730A3` | `Rgba(67, 56, 202, 255)` `#4338CA` |
| `Outline` | `outline` | A tonal button's border and pressed fill, progress tracks. | `Rgba(212, 212, 216, 255)` `#D4D4D8` | `Rgba(63, 63, 70, 255)` `#3F3F46` |
| `Danger` | `danger` | Errors and destructive text and swipe backings. | `Rgba(220, 38, 38, 255)` `#DC2626` | `Rgba(248, 113, 113, 255)` `#F87171` |
| `Scrim` | `scrim` | The shade behind a dialog. | `Rgba(9, 9, 11, 102)` (zinc 950, 40% alpha) | `Rgba(0, 0, 0, 153)` (black, 60% alpha) |
| `Separator` | `separator` | Lines between rows and sections and around a card: the divider draws it. | `Rgba(228, 228, 231, 255)` `#E4E4E7` | `Rgba(39, 39, 42, 255)` `#27272A` |
| `Fill` | `fill` | The fill of a quiet control (a bordered button, a segmented track, an off switch); the dark theme's tonal fill and its sheet. The default look gives it the value of `SurfacePressed`. | `Rgba(244, 244, 245, 255)` `#F4F4F5` | `Rgba(39, 39, 42, 255)` `#27272A` |
| `Hover` | `hover` | A control under the pointer: a button, a row, a tab, a segment or a chip that has no stronger fill of its own, and an empty checkbox or radio. The default look gives it the value of `SurfacePressed` at `Touch`, and that colour at 0.6 at `Compact`, so a press is a step stronger. | as `SurfacePressed` (`Compact`: at 0.6) | as `SurfacePressed` (`Compact`: at 0.6) |
| `Focus` | `focus` | The focus ring's colour. In the default look indigo 500 in light and 400 in dark. Wholly see-through it draws no ring, as in Glass in an inactive window. A snackbar's button keeps a `Surface` ring on its inverse fill. | `Rgba(99, 102, 241, 255)` `#6366F1` | `Rgba(129, 140, 248, 255)` `#818CF8` |
| `PrimaryFill` | `primary_fill` | The filled button's container, which a look may make darker than `Primary`. In the default look indigo 600 in both themes. | `Rgba(79, 70, 229, 255)` `#4F46E5` | `Rgba(79, 70, 229, 255)` `#4F46E5` |
| `FieldBorder` | `field_border` | A text field's 1 dp border; later a switch's off track and a checkbox's border. A look may draw it stronger than `Outline`. In the default look zinc 500 (3:1 on the surfaces). | `Rgba(113, 113, 122, 255)` `#71717A` | `Rgba(113, 113, 122, 255)` `#71717A` |
| `DangerFill` | `danger_fill` | The container of a `ButtonVariant::Danger` button. A fill, so a look may draw it darker than `Danger`. In the default look red 600 in both themes. | `Rgba(220, 38, 38, 255)` `#DC2626` | `Rgba(220, 38, 38, 255)` `#DC2626` |
| `DangerHover` | `danger_hover` | The danger button's container under the pointer. Red 700. | `Rgba(185, 28, 28, 255)` `#B91C1C` | `Rgba(185, 28, 28, 255)` `#B91C1C` |
| `DangerPressed` | `danger_pressed` | The danger button's container while pressed, and the colour of its line. Red 800. | `Rgba(153, 27, 27, 255)` `#991B1B` | `Rgba(153, 27, 27, 255)` `#991B1B` |
| `OnDanger` | `on_danger` | Text and icons on `DangerFill`. A role of its own, so an app accent whose `OnPrimary` is dark does not put a dark label on red. White: 4.83:1 on `DangerFill`. | `Rgba(255, 255, 255, 255)` `#FFFFFF` | `Rgba(255, 255, 255, 255)` `#FFFFFF` |
| `SegmentTrack` | `segment_track` | The sunken track of a `segmented` control. In the default look zinc 100 in light and zinc 950 in dark. | `Rgba(244, 244, 245, 255)` `#F4F4F5` | `Rgba(9, 9, 11, 255)` `#09090B` |
| `SegmentThumb` | `segment_thumb` | The thumb under the chosen segment. White in light, zinc 800 in dark. | `Rgba(255, 255, 255, 255)` `#FFFFFF` | `Rgba(39, 39, 42, 255)` `#27272A` |
| `OnSegmentTrack` | `on_segment_track` | The label of an unchosen segment, on the track (zinc 600 and 400: 500 on 100 is 4.40:1). The chosen label is `OnSurface`. | `Rgba(82, 82, 91, 255)` `#52525B` | `Rgba(161, 161, 170, 255)` `#A1A1AA` |
| `ControlAccent` | `control_accent` | The accent on controls: a checked box, an on track. Indigo 600 in light and indigo 500 in dark (3.97:1 on the surface, where 600 is 2.82:1). | `Rgba(79, 70, 229, 255)` `#4F46E5` | `Rgba(99, 102, 241, 255)` `#6366F1` |
| `SwitchOn` | `switch_on` | The track of an on switch; the default look gives it `ControlAccent`'s value, and an app accent drives both. | as `ControlAccent` | as `ControlAccent` |
| `SwitchOff` | `switch_off` | The track of an off switch. Zinc 500 in both themes (3:1 on the surfaces). | `Rgba(113, 113, 122, 255)` `#71717A` | `Rgba(113, 113, 122, 255)` `#71717A` |
| `SwitchOffHover` | `switch_off_hover` | The off track of a `switch` under the pointer. Zinc 600 and zinc 400. | `Rgba(82, 82, 91, 255)` `#52525B` | `Rgba(161, 161, 170, 255)` `#A1A1AA` |
| `SwitchKnob` | `switch_knob` | The knob of a switch, and by default the check and the dot of a checkbox and a radio on `ControlAccent` (`CheckboxStyle::mark_role`, `RadioStyle::mark_role`). White, with or without an accent: the knob on the off track, which is not the accent, is always `SwitchKnob` (white reads 7.73:1 on Soft's light hover track, where black would read 2.72:1). The knob on the on track is the switch style's `on_knob_role`, `SwitchKnob` by default. Under an app's accent Soft sets that role and the checkbox's and radio's `mark_role` to `OnPrimary`, `on_accent` of the accent, as Material 3's selected switch handle takes the on-primary colour; the on track and the filled box are the accent. Glass keeps the knob white on every accent, as Apple's is, set apart from the track by its shadow, and draws the check and the dot in `OnPrimary`. | `Rgba(255, 255, 255, 255)` `#FFFFFF` | `Rgba(255, 255, 255, 255)` `#FFFFFF` |
| `TileBlue`, `TileOrange`, `TilePurple`, `TileIndigo`, `TileGreen` | `tile_blue` ... `tile_green` | The fill of a list row's icon tile. Soft draws all five as `Fill`, so its tiles are neutral whatever role a row names; Glass draws Apple's system colours. | `Rgba(244, 244, 245, 255)` `#F4F4F5` (all five) | `Rgba(39, 39, 42, 255)` `#27272A` (all five) |
| `OnTile` | `on_tile` | The symbol on an icon tile. Soft's is `Icon`'s value; Glass's is white. | `Rgba(63, 63, 70, 255)` `#3F3F46` | `Rgba(212, 212, 216, 255)` `#D4D4D8` |
| `FieldBorderHover` | `field_border_hover` | A text or search field's border under the pointer, while the field has no focus. Zinc 600 and zinc 400. | `Rgba(82, 82, 91, 255)` `#52525B` | `Rgba(161, 161, 170, 255)` `#A1A1AA` |
| `AccentTint` | `accent_tint` | The accent at a low strength: a selected row, a selected tab's pill. Indigo 600 at 0.08 in light, indigo 400 at 0.12 in dark. | `Rgba(79, 70, 229, 20)` | `Rgba(129, 140, 248, 31)` |
| `AccentTintStrong` | `accent_tint_strong` | The accent at a higher strength: a pressed selected row, a field's focus halo. Indigo 600 at 0.14, indigo 400 at 0.20. | `Rgba(79, 70, 229, 36)` | `Rgba(129, 140, 248, 51)` |
| `OnSurfaceFaint` | `on_surface_faint` | Placeholders, chevrons, counts beside a chevron, disabled text. Zinc 400 and zinc 500: 2.56:1 and 3.67:1 on the surface, so nothing that carries information uses it, and Increase Contrast leaves it as it is. | `Rgba(161, 161, 170, 255)` `#A1A1AA` | `Rgba(113, 113, 122, 255)` `#71717A` |
| `Icon` | `icon` | An icon beside text. Zinc 700 and zinc 300. | `Rgba(63, 63, 70, 255)` `#3F3F46` | `Rgba(212, 212, 216, 255)` `#D4D4D8` |
| `ChipOn` | `chip_on` | The fill of a chosen chip. Neutral, so the accent stays rare: zinc 900 in light, zinc 50 in dark. | `Rgba(24, 24, 27, 255)` `#18181B` | `Rgba(250, 250, 250, 255)` `#FAFAFA` |
| `OnChipOn` | `on_chip_on` | The label of a chosen chip: zinc 50 in light, zinc 950 in dark. | `Rgba(250, 250, 250, 255)` `#FAFAFA` | `Rgba(9, 9, 11, 255)` `#09090B` |
| `FillPressed` | `fill_pressed` | A row, a chip or a tab pill while pressed, one step stronger than `Fill`: zinc 200 in light, zinc 700 in dark. | `Rgba(228, 228, 231, 255)` `#E4E4E7` | `Rgba(63, 63, 70, 255)` `#3F3F46` |
| `DangerContainer` | `danger_container` | The box of a `notice` in the danger tone: a quiet tint of the look's red. Red 100 in light, red 950 in dark. | `Rgba(254, 226, 226, 255)` `#FEE2E2` | `Rgba(69, 10, 10, 255)` `#450A0A` |
| `OnDangerContainer` | `on_danger_container` | The text and the button's label on `DangerContainer`: red 900 in light (8.20:1), red 200 in dark (11.16:1). | `Rgba(127, 29, 29, 255)` `#7F1D1D` | `Rgba(254, 202, 202, 255)` `#FECACA` |
| `Chrome` | `chrome` | The window's own surface around its content: the fill of a `sidebar`'s pane, and the box an app paints behind the sidebar. Zinc 100 in light, zinc 950 in dark. | `Rgba(244, 244, 245, 255)` `#F4F4F5` | `Rgba(9, 9, 11, 255)` `#09090B` |
| `OnChrome` | `on_chrome` | Text on `Chrome`, the labels of a sidebar's rows: zinc 600 in light (7.03:1), zinc 400 in dark (7.76:1). | `Rgba(82, 82, 91, 255)` `#52525B` | `Rgba(161, 161, 170, 255)` `#A1A1AA` |
| `OnChromeMuted` | `on_chrome_muted` | Secondary text on `Chrome`, a sidebar's title: the same two steps as `OnChrome`. | `Rgba(82, 82, 91, 255)` `#52525B` | `Rgba(161, 161, 170, 255)` `#A1A1AA` |
| `SidebarSelected` | `sidebar_selected` | The fill of a sidebar's selected row: white in light, zinc 800 in dark. | `Rgba(255, 255, 255, 255)` `#FFFFFF` | `Rgba(39, 39, 42, 255)` `#27272A` |
| `OnSidebarSelected` | `on_sidebar_selected` | The label, the icon and the focus ring of the selected row. | `Rgba(24, 24, 27, 255)` `#18181B` | `Rgba(250, 250, 250, 255)` `#FAFAFA` |
| `SidebarIcon` | `sidebar_icon` | The icon of a sidebar's row that is not selected: the same step as `OnChrome`. | `Rgba(82, 82, 91, 255)` `#52525B` | `Rgba(161, 161, 170, 255)` `#A1A1AA` |

The nineteen roles from `ControlAccent` to `FillPressed` are for the controls the gallery redesign adds (the switch, the grouped list, the avatar, the chip, the search field and the tab bar); each widget reads its roles as it is built (the switch reads `ControlAccent`, `SwitchOn`, `SwitchOff`, `SwitchKnob` and `FillPressed`; the grouped list reads `FillPressed`, the five tile roles, `OnTile`, `AccentTint`, `AccentTintStrong` and `OnSurfaceFaint`). Glass (`framebind-look-glass`) sets them from Apple's colours: `ControlAccent` is `Primary`, `SwitchOn` and `TileGreen` are `systemGreen`, the other tiles are `systemBlue`, `systemOrange`, `systemPurple` and `systemIndigo` (measured on macOS 27.3), `OnTile` is white, `ChipOn` is `PrimaryFill` with a white `OnChipOn` (`on_accent` of an app's accent), `SwitchOff` is `systemFill`, and `OnSurfaceFaint` is `tertiaryLabel` (UIKit's values on the iPhone, measured on the Mac). The two roles after them, `DangerContainer` and `OnDangerContainer`, are the danger tone of `notice`; Apple has no such container, so Glass derives both from `systemRed` and makes them opaque: light `Rgba(255, 231, 232, 255)` (the red at 0.12 over white) with `Rgba(166, 36, 39, 255)` (6.14:1), dark `Rgba(73, 36, 38, 255)` (the dark red at 0.20 over the dark `Surface`) with `Rgba(255, 142, 143, 255)` (6.09:1), the same at both densities. An app accent drives `ControlAccent`, the two tints and, in Soft, `SwitchOn`; Soft's marks on the accent (the check, the dot and the knob on the on track) take `OnPrimary` then, and `SwitchKnob` stays white. In Glass `SwitchOn` and the tiles stay system colours, and `SwitchKnob` stays white, as Apple's knob is on every tint: on a light accent the `Compact` knob on its accent track reads below 3:1 (1.70:1 on #FFB59E), as on iOS. Glass's checkbox and radio styles draw the check and the dot in `OnPrimary`, which is `on_accent` of an app's accent, so they reach contrast on any accent (12.36:1 on #FFB59E).

While `Env::window_active` or `Env::window_focused` is false (on the native Mac an inactive window, and one behind a sheet or a panel) Glass takes the accent from its controls, an app's accent too, as AppKit does (measured on macOS 26.6): `PrimaryFill`, `DangerFill` and `DangerHover` are the plain bezel, black at alpha 20 in light and white at 20 in dark, with `OnPrimary` and `OnDanger` in the text's colour; `ChipOn`, `AccentTint` and `SidebarSelected` are 220, 220, 220 and 70, 70, 70; `ControlAccent` and `SwitchOn` 136, 136, 136 and 123, 123, 123, which is stronger than AppKit's to keep 3:1; `SidebarIcon` 132, 132, 132 and 145, 145, 145; `Focus` is see-through; `Controls::tinted_ink` is `OnSurface` and `Controls::accent_fill` is `ControlAccent`. `Primary`, the accent as text or as an icon, `OnChrome`, `Danger` and the tile roles keep their colours, as in AppKit.

The last six roles are the sidebar's. In Glass `Chrome` is 231, 231, 232 in light, the look's sidebar tint over the Mac's page, and 37, 38, 40 in dark, the colour the Mac's own sidebar draws; `OnChrome` and `OnChromeMuted` are Apple's label colours as they look on that pane, opaque; `SidebarSelected` and `SidebarIcon` are `Primary`, which follows an app accent, with a white `OnSidebarSelected` (`on_accent` of an app's accent). White on Apple's blue is 3.52:1 in light and 3.23:1 in dark, the light `OnChromeMuted` on the pane is 3.17:1 at `Touch` and 3.78:1 at `Compact`, and the light `SidebarIcon` on it is 2.84:1: Apple's own colours, recorded with their ratios in the package's tests.

### `TypeRole`, `TypeScale` and `TypeStyle`

```rust
#[non_exhaustive]
pub enum TypeRole { Title, Headline, Body, Label, Caption, Display, Number }

#[non_exhaustive]
pub struct TypeScale { pub title: TypeStyle, pub headline: TypeStyle, pub body: TypeStyle, pub label: TypeStyle, pub caption: TypeStyle, pub display: TypeStyle, pub number: TypeStyle }
impl TypeScale { pub fn get(&self, role: TypeRole) -> TypeStyle }

#[non_exhaustive]
pub struct TypeStyle { pub size: f32, pub line_height: f32, pub weight: u16 }
impl TypeStyle { pub const fn new(size: f32, line_height: f32) -> Self; pub const fn with_weight(self, weight: u16) -> Self; pub fn text_style(self) -> TextStyle }
```

`TypeStyle.size` is the font size in dp before the font scale; `TypeStyle.line_height` is a
multiple of the size. `TypeScale::get` maps a role to its style. `TypeStyle::text_style`
turns the style into the text engine's `TextStyle` (from `framebind-text`, re-exported by `framebind-core`)
with every other setting at its default; pass it to `cx.text` or the canvas painter.

`TypeStyle.weight` is the font weight as `TextStyle::weight` numbers it, and `text_style()` sets
it. `TypeStyle::new` gives 400 (regular); the default look's roles are 400, 500 and 600 (the
table below), plus the user's bold text adjustment; `with_weight` changes it.

| `TypeRole` | `TypeScale` field | Use | Size (dp) | Line height | Line height (dp) |
| --- | --- | --- | --- | --- | --- |
| `Title` | `title` | A screen's title. | 20 | 1.3 (26 dp) | 26, weight 600 |
| `Headline` | `headline` | A section heading; the dialog title. | 16 | 1.375 (22 dp) | 22, weight 600 |
| `Body` | `body` | Running text; field text; snackbar message. | 16 | 1.5 (24 dp) | 24, weight 400 |
| `Label` | `label` | Buttons, tabs and other controls. | 15 | 1.333 (20 dp) | 20, weight 500 |
| `Caption` | `caption` | Small supporting text. | 13 | 1.385 (18 dp) | 18, weight 400 |

The sizes are those of `Density::Touch`; at `Compact` the scale is 15, 13, 13, 13 and 12 dp on
lines of 20, 18, 20, 18 and 16 dp.

`TypeRole::Display` and `TypeRole::Number` (`TypeScale::display` and `number`, set with `TypeScale::with_display` and `with_number`) are two more roles: a page's large title and a large figure. `TypeScale::new` keeps its five arguments and gives both the `title` style. The default look's Display is 28 dp on a 34 dp line at weight 600 at `Touch` and 22 on 28 at `Compact`; its Number is 32 on 36 at `Touch` and 22 on 28 at `Compact`, weight 600. Glass's Display is Apple's Large Title, 34 on 41 bold at `Touch` and 26 on 32 bold at `Compact`, and its Number is 22 on 28 at `Touch` and 22 on 26 at `Compact`, semibold. Text in `Display` is a heading for accessibility services, as `Title` and `Headline` are; `Number` is not. Tracking and tabular figures wait for the text engine.

At font scale 2 each size doubles at layout time (`framebind-core` lays text out at
dp × density × font scale); the tokens themselves do not change.

```rust
// From examples/widget-pack/src/meter.rs.
let word = cx.text(
    move || "Strong".to_owned(),
    move || {
        let t = source.get(); // `source` is theme_source(cx)
        (t.type_scale.get(TypeRole::Caption).text_style(), t.colors.get(ColorRole::Primary))
    },
);
```

### Looks: `set_look` and `ThemeSource`

A look turns a `LookInput` (`dark`, `density`, `reduce_transparency`, `increase_contrast`,
`power_saving` and an optional `Accent`) into a `Theme`. An app starts with `DEFAULT_LOOK`: the
Soft (see "The Soft look" below), at both densities. `SOFT` is the default look under its own
name. `set_look(look)` installs
another for the current app, with no `BuildCx`, so a handler can call it; every widget repaints
with no rebuild, and two apps on one thread keep their own looks. `set_look` panics outside
`Runtime::enter`.

```rust
pub struct LookInput { pub dark: bool, pub density: Density, pub reduce_transparency: bool,
                       pub increase_contrast: bool, pub power_saving: bool, pub accent: Option<Accent> }
pub struct Accent { pub light: Rgba, pub dark: Rgba }                 // Accent::new(light, dark)
impl From<SystemAccent> for Accent                                   // the platform's accent
pub fn on_accent(fill: Rgba) -> Rgba                                 // white or black, 4.5:1 on it
pub fn pressed_accent(fill: Rgba) -> Rgba                            // moved away from that label
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32                      // WCAG 2 ratio, 1 to 21
pub fn contrast_ratio_linear(a: [f32; 4], b: [f32; 4]) -> f32       // the same, of linear light
pub struct Look { /* fn pointers: Copy */ }
impl Look {
    pub const fn new(theme: fn(LookInput) -> Theme) -> Look
    pub const fn with_accent(self, accent: Accent) -> Look
    pub const fn with_adjust(self, adjust: fn(LookInput, Theme) -> Theme) -> Look
    pub fn theme(&self, input: LookInput) -> Theme
}
pub fn set_look(look: Look)
pub fn theme_source(cx: &BuildCx) -> ThemeSource
impl ThemeSource { pub fn get(&self) -> Theme }
```

`Look::theme` runs the look's function with the look's accent in `input.accent`, then the adjust
function on its result. The default look reads the accent for `Primary`, `PrimaryFill`,
`Focus`, `ControlAccent`, `SwitchOn` and the two tints, derives `PrimaryPressed` from it
(`pressed_accent`), gives `OnPrimary` `on_accent` of it, draws the knob on the on track, the check
and the dot in `OnPrimary`, and leaves every other role as it is.

`on_accent(fill)` is the label for an accent fill: white where white on `fill` reaches 4.5:1
(WCAG's bar for body text), black otherwise; one of the two always reaches it: white falls short
where the fill's luminance L is above 1.05 / 4.5 - 0.05, about 0.183, and there black's ratio
(L + 0.05) / 0.05 is above 4.67:1. `pressed_accent(fill)` is the pressed fill for it: `fill`
moved a quarter of the way away from that label, so the label keeps 4.5:1 or more. Soft and Glass set the labels on their accent fills with it, so a
light accent, such as Android's dynamic colour in the dark theme, gets a black label. It reads the
colour as opaque: the label of a see-through accent over what shows through is the app's to check.

`contrast_ratio(a, b)` is WCAG 2's contrast ratio of two sRGB colours, from 1 (the same
luminance) to 21 (black and white), in either order; `contrast_ratio_linear(a, b)` is the same of
two colours already in linear light, as the renderer's instances carry them. Neither reads alpha,
so the caller lays a see-through colour, premultiplied or not, over its opaque background first.

`Accent::from(SystemAccent)` takes core's `Env::system_accent` as the app's accent, so an app
that follows the platform's accent colour installs `look.with_accent(accent.into())` while it is
`Some`, and its own look while it is `None`. A look follows it only when the app does this.

```rust
// A brand colour, and one token the accent does not cover.
const BRAND: Look = DEFAULT_LOOK
    .with_accent(Accent::new(Rgba(0, 120, 60, 255), Rgba(120, 240, 180, 255)))
    .with_adjust(roomier);

fn roomier(_: LookInput, base: Theme) -> Theme {
    let mut theme = base;
    theme.controls = Controls::new(48.0, 52.0, 56.0, 0.0, 1.0, 2.0, 2.0);
    theme
}

// In a handler: switch the running app's look.
set_look(BRAND);
```

`ThemeSource` is what a widget reads. The app has one memo over the installed look and the
`Env` signals of a `LookInput` (`dark`, `density`, `reduce_transparency`, `increase_contrast`,
`power_saving`, `window_active`, `window_focused`, `backdrop_blur_available`, `glass_material`),
made by the first `theme_source(cx)` in a root scope that no subtree owns; `source.get()` inside a
binding reads that one memo and allocates nothing. A change of any input that makes a different
theme reruns the bindings; one that makes an equal theme (power saving under the default look)
reruns none. A custom widget reads it, not `default_theme(dark.get())`, to follow looks. Inside a
[`theme_override`](#theme_override), `theme_source(cx)` gives the nearest override's memo in place
of the app's; finding it walks the scopes up to that override, or to the root, and touches no
heap.

`Look` has no equality, so every `set_look` call reruns what reads the theme, whether or not
the look differs; the rerun repaints nothing when the theme is equal. Under an accent Soft
and Glass derive a pressed filled button's `PrimaryPressed` from the accent with
`pressed_accent`, away from its label (with no accent Glass draws its blue at 0.7 over the card);
another look derives it in its function or its adjust function.

### `theme_override`

```rust
pub fn theme_override<V: View>(adjust: fn(LookInput, Theme) -> Theme, child: V) -> impl View
```

`child` under the theme around it passed through `adjust`: every widget in `child`, however deep,
draws with that theme, and nothing outside it does. Wrap one widget to theme it alone, or a part
of the screen to theme all of it. It is built on core's
[`provide`](framebind-core.md) (D-VIEW-14): it adds a scope and a memo, and no element.

```rust
fn danger_buttons(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::PrimaryFill, base.colors.danger_fill)
        .with_role(ColorRole::OnPrimary, base.colors.on_danger);
    themed
}

row((button("Keep"), theme_override(danger_buttons, button("Discard"))))
```

- **What `adjust` gets:** the theme of the nearest override around this one, else the app's, and
  the input a look's adjust function gets, with the installed look's accent in `input.accent`. One
  adjust function serves `Look::with_adjust` and an override alike. Nested overrides apply from the
  outside in, the innermost last.
- **It follows the app:** a change of the installed look, dark mode, the density or the display
  settings reruns the override's memo from the theme above it and repaints the subtree with no
  rebuild.
- **The target floor holds:** a `Controls::min_target` that `adjust` sets under the density's
  floor (44 dp at `Touch`, 24 dp at `Compact`), or that is not finite, becomes the floor, as for a
  look, so the hit outset of a button in the subtree still reaches it.
- **Where a view looks from** (`inherited`'s rule): what `show_when` or a list builds later inside
  the override, and a dialog built inside it, take its theme. A screen pushed onto a navigator
  takes the theme where the navigator was built, and a snackbar the theme where its host was
  built, whichever button pushed or showed it.
- **`child` can be a ready view:** a widget reads its theme while it builds, with a `BuildCx`, and
  `child` is built inside the override.
- **Not checked: contrast and the display settings.** The framework checks no colour pair that
  `adjust` sets: a fill needs the label colour that goes on it (`OnPrimary` with `PrimaryFill`,
  as above), and its contrast is the app's to check (`on_accent` gives the label for a fill).
  Honouring
  `input.increase_contrast` and `input.reduce_transparency` is `adjust`'s job too: it runs after
  the look's function, so an `adjust` that sets a glass material brings back the glass a look
  changed under Reduce Transparency.
- **No theme per widget kind:** an override changes the roles every widget in it reads.
- **`adjust` runs** once when the override is first read, then once per change of the theme above
  or of an input (dark mode, the density, a display setting, the installed look); never at rest,
  on a font-scale change or on an unrelated signal's write (`adjust_runs_only_when_its_inputs_change`).
- **Costs** (pinned in `src/tests/theme_override.rs`): reading the theme allocates nothing, and
  finding the source three overrides deep allocates nothing. Finding it walks the scopes from the
  widget up: on an Apple silicon Mac, in release, about 81 ns for a widget 30 scopes deep with no override,
  against about 8 ns for the app's single lookup before overrides existed
  (`theme_source_walk_time`, ignored by default; 1.05 µs against 88 ns in a debug build). It is
  paid once per widget build. A look or dark-mode switch costs a
  page under one override 2 more heap operations than the same page with none (the override memo's
  new value: 4 against 2), and the frame after it 0. At rest it asks for no frame, and a hidden
  override leaves no live reactive node.

### The Soft look

`SOFT` is the default look under its own name (`DEFAULT_LOOK` is the same value): an app that
never installs a look draws it, and an app on any platform keeps it by installing `SOFT`. An
Apple app installs `GLASS` from `framebind-look-glass`. The old default look is not kept: an app
that wants its values copies them from `CHANGELOG.md` through `Look::new` or `with_adjust`.

- **Colours.** Tailwind's zinc for every neutral and one indigo accent. Light: `Background` zinc
  50, `Surface` white, `OnSurface` zinc 900, `OnSurfaceMuted` zinc 500, `Fill`, `Hover` and
  `SurfacePressed` zinc 100, `Separator` zinc 200, `Outline` zinc 300 (the secondary button's
  hairline border), `Primary` (accent text) and `PrimaryFill` indigo 600 (`#4f46e5`), `PrimaryPressed`
  indigo 800, `Focus` indigo 500, `Danger` red 600, `OnPrimary` white, `FieldBorder` zinc 500, and
  the danger button's `DangerFill`, `DangerHover` and `DangerPressed` red 600, 700 and 800 with a
  white `OnDanger` (4.83:1, no exception), and a notice's `DangerContainer` red 100 with
  `OnDangerContainer` red 900 (8.20:1). Dark: `Background` zinc 950,
  `Surface` zinc 900, `OnSurface` zinc 50, `OnSurfaceMuted` zinc 400, `Fill`, `Hover` and
  `SurfacePressed` zinc 800, `Separator` zinc 800, `Outline` zinc 700, `Primary` and `Focus` indigo
  400, `PrimaryFill` indigo 600, `PrimaryPressed` indigo 700, `Danger` red 400, `DangerContainer`
  red 950 with `OnDangerContainer` red 200 (11.16:1). The scrim is zinc
  950 at 0.40 in light and black at 0.60 in dark. Every text pair the look names meets 4.5:1
  except two. `OnSurfaceMuted` on `Fill` in light (4.40:1) is not used as a pair. The label of a
  pressed tonal button, `Primary` on `Outline`, is 4.25:1 in light and 3.50:1 in dark: a state of
  a moment, held to 3:1 as in the default look.
  `SOFT.with_accent(..)` replaces `Primary`, `PrimaryFill`, `Focus`, `ControlAccent`, `SwitchOn`
  and the tints, derives `PrimaryPressed`, sets `OnPrimary` to `on_accent`, and draws the knob on
  the on track, the check and the dot in `OnPrimary`.
- **Type.** `Title` 20/26 at weight 600, `Headline` 16/22 at 600, `Body` 16/24, `Label` 15/20 at
  500 and `Caption` 13/18 at `Touch`; 15/20, 13/18, 13/20, 13/18 and 12/16 at `Compact`.
  `Space` is 4, 8, 12, 16 and 24 dp. Radii are `s` 8, `m` 12 and `l`
  16 dp (6, 8 and 12 at `Compact`).
- **Controls.** `Touch`: 48 dp targets, 44 dp buttons and fields (drawn 44 dp tall and tapped over
  the 48 dp target through a hit outset), 56 dp rows, a 1 dp border and line, rounded buttons of 12 dp, a 2 dp focus
  ring 2 dp out with a gap. `Compact`: 24 dp targets, 32 dp controls and rows, buttons of 8 dp; a
  text field there is 44 dp tall, its 20 dp line and 2 x 12 dp of padding, since its box is the
  taller of the control height and its content (measured in `tests/soft.rs`).
- **Materials.** Every role is a solid `Surface`, except the sheet in dark (`Fill`) and the sidebar (`Chrome`). Increase Contrast makes `Separator` zinc 500
  and `OnSurfaceMuted` zinc 600 (dark: zinc 300) and leaves `Outline` as it is, since `Outline`
  is also the pressed tonal button's fill under its `Primary` label and the progress track under
  its bar; Reduce Transparency and power saving change nothing.

- **Levels.** A card has a 1 dp `Separator` line and no shadow, with radius 16 dp (12 at
  `Compact`). A menu and a snackbar have radius 12 (10) and one shadow 6 dp down with a sigma of
  10 dp, zinc 950 at alpha 26 in light and black at 128 in dark; a menu also has a 1 dp line
  (`Separator` in light, `Outline` in dark), and the snackbar has none, because its fill is the
  inverse colour. A dialog has radius 20 (14), the same line and a shadow 20 dp down with a
  sigma of 24 dp, alpha 51 in light and 153 in dark. The sigma is half the design's CSS blur.
- **Sheet material.** A menu, a swiped row's sheet and a dialog are white in light and `Fill`
  (zinc 800) in dark, one step above the card.
- **Tonal button.** It rests on white (`Surface`) in light and on `Fill` in dark, with a 1 dp
  `Outline` border (`Controls::border_width`) and presses to `Outline`.
- **Field border.** `FieldBorder` is zinc 500 in both themes (4.83:1 and 3.67:1 on `Surface`), so
  a text field passes WCAG 1.4.11's 3:1. The divider draws `Separator`.

What the design draws that no token carries is left out. The hover steps of the primary fill and the
accent on controls have no role: a filled button goes half way to its pressed fill under the pointer,
and an on switch does not change. A secondary button's lift shadow and its
`OnSurface` label (Soft's label is the accent) each need a token for one widget. A snackbar's dark
fill (zinc 800 with a zinc 50 label) needs a fill and a label role of its own, so the snackbar
keeps its inverse fill in every look. The progress track stays `Outline`. The design's table
9.6.5 keeps the values. The gallery's Lab page shows the look as the widgets draw it.

### `Controls`

```rust
pub struct Controls {
    pub min_target: f32, pub control_height: f32, pub row_height: f32, pub border_width: f32,
    pub separator_width: f32, pub focus_ring_width: f32, pub focus_ring_offset: f32,
    pub focus_ring_gap: bool, pub button_shape: ButtonShape, pub toggle_shape: ToggleShape,
    pub tonal_fill: ColorRole, pub tinted_ink: ColorRole, pub accent_fill: ColorRole,
    pub segmented: SegmentedStyle, pub switch: SwitchStyle,
    pub list: ListStyle, pub tab_bar: TabBarStyle, pub chip: ChipStyle, pub top_bar: TopBarStyle,
    pub search: SearchStyle, pub checkbox: CheckboxStyle, pub radio: RadioStyle,
    pub slider: SliderStyle, pub sidebar: SidebarStyle, pub scroll_bar: ScrollBarStyle,
}
#[non_exhaustive]
pub struct SegmentedStyle {
    pub track_height: f32, pub thumb_inset: f32, pub gap: f32, pub label_padding: f32,
    pub track_line: Option<(f32, ColorRole)>, pub selected_weight: Option<u16>,
}
pub enum ButtonShape { Capsule, Rounded(f32) }
pub enum ToggleShape { Track, Checkbox }
```

`Controls::new(min_target, control_height, row_height, border_width, separator_width,
focus_ring_width, focus_ring_offset)` sets no focus ring gap, `Capsule` and `Track`;
`with_focus_ring_gap`, `with_button_shape`, `with_toggle_shape`, `with_tonal_fill`,
`with_tinted_ink` and `with_accent_fill` copy it with one field changed. `tinted_ink` is the colour of
a tonal button's label and of a selected row's check, and `accent_fill` that of a progress bar's filled
part, of a text selection (see-through) and of its handles; both are `Primary` unless a look says otherwise. `Controls::new` sets `tonal_fill` to `SurfacePressed`: the role a tonal button
rests on. `TOUCH_CONTROLS` is the default look's at `Density::Touch`: 48 dp targets
(`MIN_TOUCH_DP`), 44 dp controls (drawn at 44 dp and tapped over the 48 dp target), 56 dp rows,
a 1 dp border and 1 dp separators, a 2 dp focus ring 2 dp out with a gap, rounded buttons of
12 dp and a `Surface` tonal fill (the dark theme's is `Fill`, set by the look). At
`Density::Compact` the default look's targets are 24 dp, its controls 32 dp, its rows 32 dp and
its buttons 8 dp, with the rest as at `Touch`. A button, an icon button and a text field's box are `control_height` tall and are tapped
over `min_target`: the control sets a hit outset (`BuildCx::bind_hit_outset`) of half of what
its height lacks, above and below, and an icon button, which is `control_height` square, on every
side. The outset is 0 where `control_height` is at least `min_target`. A snackbar's bar and
action are `control_height` tall and never under `min_target`, and are drawn at that height. A
button takes its corners from `button_shape`; a secret field's eye is at least `min_target`
wide and as tall as the box. The accessibility bounds and the focus ring are the drawn box. The
outset reads the look's tokens, not the laid-out size, so a label that grows with the font scale
keeps its outset, and a button narrower than the target gets none sideways. The look's `min_target` is at
least 44 dp at `Touch` and 24 dp at `Compact` (the contract's rule 4), and that floor holds by
construction: the app's `ThemeSource` raises a smaller `min_target`, or one that is not finite
(NaN or infinite), to the floor, whatever a look or its adjust function sets. A field's vertical
padding is what centres one line of its body text in `control_height`, at most `SPACE.m`, so its
box is `control_height` tall at either density and grows with the font scale.
No widget has a row height of its own: `virtual_list` keeps the `row_height` it was built with,
so its rows do not follow a density switch; an app that wants them to builds the list again, or
reads `Controls::row_height` for its own rows. A tonal button draws `border_width` as a hairline in
`Outline` (1 dp in the default look) and rests on `tonal_fill`; a danger button draws it in
`DangerPressed`; the divider is `separator_width`
tall. The `segmented` field holds the segmented control's metrics (`SegmentedStyle`, with
`with_track_line` and `with_selected_weight`; `TOUCH_SEGMENTED` is the default look's at `Touch`: a
42 dp track with a 1 dp `Separator` line, a 3 dp thumb inset, 2 dp between segments and 14 dp beside
a label; at `Compact` 30 dp, 2 dp, 2 dp and 10 dp); `Controls::with_segmented` copies the controls
with it set. No other widget reads the remaining fields.

`Controls` also holds the metrics of six more controls, each a `#[non_exhaustive]` struct with a `const fn new` and `with_` copies, set per density by the look and read by no widget yet: `switch: SwitchStyle` (track width and height, knob width, knob inset, how much the knob widens when pressed, and the knob's `ShadowStyle`; a look that draws a checkbox puts the box's width and height in the track's), `list: ListStyle` (the heights of a one-line and a two-line row, the row padding, the icon tile's side and the avatar's, the separator inset of a row with no leading slot, the space above a section, and, set by `with_leading_gap` and `with_tile`, the gap after a leading slot and the tile's radius and optional line; a separator starts at the text of a row with a leading slot), `tab_bar: TabBarStyle` (the height, the item and pill widths, where 0 means the item shares the bar equally and the pill is as wide as its item, the pill height, the icon size, the bottom and side insets, and, set by `with_pill_role`, `with_label_in_pill` and `with_label`, the pill's colour role, whether the pill holds the label, and the label's size and weight; a bar with a side inset floats as a capsule, centred, 90 dp a tab (more at a text size above 1: 90 dp times `Env::font_scale`) within the window's width less its side insets and within 480 dp, so it hugs its tabs in a wide window), `chip: ChipStyle` (the height, padding, the gap between chips, the label size and, from `with_fill`, the fill's role; its line is `border_width` in `Outline`), `top_bar: TopBarStyle` (the height, the height with a large title, the icon button's side, the title's inset) and `search: SearchStyle` (whether the field is a capsule, the fill's role and the border's role, or none). `Controls::with_switch`, `with_list`, `with_tab_bar`, `with_chip`, `with_top_bar` and `with_search` copy the controls with one set. `Controls::new` sets the default look's `Touch` values (switch 44 x 26 with a 22 dp knob; rows of 56 and 68 dp; a bottom bar of 80 dp; a chip of 32 dp; a top bar of 64 dp; a rounded search field on `Surface` with a `FieldBorder` line), and the default look's `Compact` takes its own switch, list, chip and top bar and `Touch`'s tab bar and search field, because a narrow `Compact` window shows the tab bar. Glass's values are in `framebind-look-glass`'s `tokens.rs` with the source of each: the 61 x 28 switch is measured on the iPad idiom, a `Compact` switch is Apple's mini switch (a 36 x 16 track), rows are 52 and 34 dp, the tab bar floats at 62 dp with its label in a `Fill` lozenge, and the search field is a capsule.

`Controls` holds the metrics of three choice controls too, each a `#[non_exhaustive]` struct with a `const fn new`, set per density by the look; `checkbox`, `radio` and `slider` read them: `checkbox: CheckboxStyle` (`new(box_size, radius, line_width, mark_inset)`: the box's side, its corner radius, the border of an empty box, and the space between the box's edge and the square its mark is drawn in; `new` gives the border `FieldBorder` and `with_border_role` changes it), `radio: RadioStyle` (`new(size, line_width, dot_size)`: the ring's diameter, its width, and the chosen radio's centre dot; the ring is `FieldBorder` and `with_border_role` changes it) and `slider: SliderStyle` (`new(track_height, thumb_height, thumb_pressed_height)`: the track's height and the thumb's height at rest and while pressed; `new` gives a disc thumb in `ControlAccent` with no shadow on a track in `FillPressed`, the slider as tall as `min_target`, and `with_thumb_width`, `with_height`, `with_track_role` and `with_thumb(role, shadow)` change those; a thumb wider than tall is a capsule, and a pressed thumb grows by `thumb_pressed_height - thumb_height` both ways; the track up to the thumb is `ControlAccent`). `Controls::with_checkbox`, `with_radio` and `with_slider` copy the controls with one set. A checked box and a chosen radio fill with `ControlAccent` and hold their mark in their style's `mark_role` (`SwitchKnob` from `new`, changed with `with_mark_role`; Glass sets `OnPrimary`); an empty one has a line in its style's `border_role`. Glass's slider track is `SwitchOff`, so recolouring that role recolours the slider; set `track_role` to separate them. `Controls::new` sets the default look's `Touch` values: a 20 dp box of radius 6 with a 1.5 dp line and its mark 2 dp inside, a 20 dp ring of 1.5 dp with an 8 dp dot, and a 4 dp track with a 20 dp thumb that is 24 dp while pressed. Its `Compact` values are a 16 dp box of radius 4, a 16 dp ring with a 6 dp dot, and a 14 dp thumb that is 16 dp while pressed. The sizes, radii and lines come from the design's tables; the mark inset, the dots and every slider value are proposals the design does not give. Glass sets the Mac's checkbox and radio at 22 dp at `Touch` (a choice: iOS draws neither), with an `OnSurfaceMuted` edge so an empty one reaches 3:1, and at the measured 16 dp at `Compact` with the same `OnSurfaceMuted` edge; its slider is 34 dp tall with a 28 dp white thumb at `Touch` and 16 dp tall with a 20 x 16 capsule thumb at `Compact`, the thumb in `SwitchKnob` with a shadow on a `SwitchOff` track (sources in `framebind-look-glass`'s `tokens.rs`).

`Controls::scroll_bar` is a `ScrollBarStyle` (`#[non_exhaustive]`), which a scroll view's and a
virtual list's bar reads (`Controls::with_scroll_bar` copies the controls with it set):
`new(thickness, inset, min_thumb)` (a thumb that fades, in `OnSurfaceMuted`, with no track), and
`with_fades`, `with_thumb_role(role)` and `with_track_role(role)`. `Controls::new` sets
`DEFAULT_SCROLL_BAR_STYLE`: a 6 dp thumb 3 dp from the edges, at least 24 dp long, that fades,
which the Glass look takes. The Soft look's `Compact` controls draw an 8 dp `Outline` thumb 2 dp
from the edges that stays, and takes 12 dp beside the content. With `ScrollBar::Look` a scroll
view draws it at `Density::Compact` only, and with `ScrollBar::Always` at every density (see
"Scroll bar" under `scroll_view`).

`Controls::sidebar` is a `SidebarStyle`, which `sidebar` reads (`Controls::with_sidebar` copies the controls with it set): `new(width, row_height, row_radius, row_inset, pane_inset, content_inset, content_radius)`, and `with_pane_radius`, `with_hover(role, share)` (the fill of a row under the pointer: a role, and how much of it is drawn) `with_selected_lift` (the selected row draws `Levels::lift`) and `with_focus_role(role)` (the ring of a row that is not selected, `Focus` unless set). `ground()` is the role the content panel stands on. `Controls::new` sets `DEFAULT_SIDEBAR_STYLE`, the default look's at both densities: 236, 30, 7, 8, 0, 6 and 8 dp, a pane with square corners, 0.55 of `FillPressed` under the pointer, and the lift. Glass's is 236, 28, 8, 10, 8, 0 and 0 dp with a pane radius of 8, all of `Hover`, no lift, and in light a ring in `PrimaryFill` (0, 113, 227: 3.80:1 on the pane, where the accent is 2.84:1).

### `Materials`, `Material`, `MaterialRole` and `GlassTokens`

```rust
pub enum MaterialRole { Bar, Floating, Sheet, Card, Sidebar, Snackbar }
pub enum Material { Solid(ColorRole), Glass(GlassTokens) }
pub struct GlassTokens { pub anchors: [GlassStyle; 5] }
pub struct Materials { pub bar: Material, pub floating: Material, pub sheet: Material, pub card: Material,
                       pub sidebar: Material, pub snackbar: Material }
```

A widget asks for a `MaterialRole` (`Flex::material`), never for glass, and the look decides what
it is made of. A `Material::Glass` holds five whole styles, `anchors`, at the level's fractions 0
(`GlassLevel::CLEAR`), 0.25, 0.5, 0.75 and 1 (`TINTED`). `GlassTokens::new(style)` uses one style
at every level, `from_anchors` sets the five, and `at(level)` gives the mix of the two neighbours
(`GlassStyle::mix`, every number). A widget on a glass material reads `Env::glass_level`
in its paint binding only and sets `Visual::glass` with `at(level)`, so the mix runs when the level,
the material or the theme changes, not in a frame; a backend without the glass
pass draws it as its fallback fill. Tokens whose five tints are opaque are painted as a plain fill
of `fallback` with its border, with no blur. `Materials::new(bar, floating, sheet, card)` builds one
with a sidebar of solid `Chrome` and a snackbar of solid `OnSurface`; `Materials::with_sidebar` and
`with_snackbar` replace those, `Materials::get(role)` reads one, and `Materials::default()` makes
every role a solid `Surface` but the sidebar's, `Chrome`, and the snackbar's, `OnSurface`.
`Button::floating()` and `IconButton::floating()` draw the control on the `Floating` material.
`LookInput::glass_material` (`with_glass_material`) gives a look the app's `Env::glass_material`.
`LookInput::window_active`, `window_focused` and `backdrop_blur_available` (`with_window_active`,
`with_window_focused`, `with_backdrop_blur_available`; all true in `LookInput::new(dark, density)`) give it the three
`Env` signals of those names; `with_reduce_transparency`, `with_increase_contrast` and
`with_power_saving` set the three asks, all false in `new`: the Glass look draws macOS's inactive glass while the first is false (no lens, no
light, more blur), and its opaque surfaces while the second is.

### `Space` and `SPACE`

```rust
#[non_exhaustive]
pub struct Space { pub xs: f32, pub s: f32, pub m: f32, pub l: f32, pub xl: f32 }
pub const SPACE: Space
```

The spacing steps, the only gaps and paddings the widgets use.

| Field | dp | Used by |
| --- | --- | --- |
| `xs` | 4 | Snackbar top and bottom padding. |
| `s` | 8 | Dialog action gap; snackbar gap. |
| `m` | 12 | Field top and bottom padding. |
| `l` | 16 | Card padding; button and field side padding; dialog margin from the safe area. |
| `xl` | 24 | Dialog padding. |

### `Radius` and `RADIUS`

```rust
#[non_exhaustive]
pub struct Radius { pub s: f32, pub m: f32, pub l: f32, pub full: f32 }
pub const RADIUS: Radius
```

| Field | dp | Used by |
| --- | --- | --- |
| `s` | 8 | Nothing by itself: the default look's snackbar radius (12 dp) comes from `Levels::standard`. |
| `m` | 12 | Fields. |
| `l` | 16 | Nothing by itself: the default look's card (16 dp) and dialog (20 dp) radii come from `Levels::standard`. |
| `full` | 999 | Pills: buttons, icon buttons, progress bar ends. |

### `MIN_TOUCH_DP`

```rust
pub const MIN_TOUCH_DP: f32 = 48.0;
```

The default look's smallest touch target at `Touch`, 48 dp (Material's
accessibility minimum), and `TOUCH_CONTROLS`' three sizes. A widget reads the current look's
`Controls::min_target` instead (24 dp at `Compact` in the default look); use that for the touch
targets of your own widgets.

## Text

### `text` and `Text`

```rust
pub fn text(content: impl Into<TextValue>) -> Text
impl Text {
    pub fn style(self, role: TypeRole) -> Self
    pub fn color(self, role: ColorRole) -> Self
    pub fn weight(self, weight: u16) -> Self
    pub fn max_lines(self, n: u32) -> Self
    pub fn live(self, live: LiveRegion) -> Self
    pub fn name(self, name: impl Into<TextValue>) -> Self
}
pub fn caption(content: impl Into<TextValue>) -> Text
```

A text leaf that shows `content`: a fixed text, or what a closure returns, following the
signals it reads.

| Option | Default | Effect |
| --- | --- | --- |
| `Text::style` | `TypeRole::Body` | The type role. |
| `Text::color` | `ColorRole::OnSurface` | The colour role. |
| `Text::weight` | the role's weight | The font weight in place of the style's: 400 regular, 700 bold, held to 1..=1000. The size and line height stay the role's. The user's bold text setting adds to it, with no rebuild. An app never builds a text by hand for a weight: `text(title).weight(500)`. |
| `Text::max_lines` | no limit | Cuts the text after `n` lines with an ellipsis. |
| `Text::sensitive` | off | Marks the text as a secret the app shows: its layout is cached nowhere and wiped when it goes, as is the element's copy of the words, and glass over it draws solid. Give the text as a closure; a fixed text is not wiped. Accessibility services still read it. |
| `Text::live` | `LiveRegion::Off` | Whether accessibility services announce the text when it changes (`LiveRegion` is `framebind-core`'s). The text keeps the role its style gives it. |
| `Text::name` | none | What accessibility services call the text, following what `name` reads; the words stay its value. Android speaks it as "name, value". |

- **Layout:** wraps at its parent's width. At font scale 2 the text doubles in size and its
  height grows to match.
- **Dark mode:** the colour role is resolved again; no rebuild.
- **Accessibility:** a label holding the text. In the `Title` and `Headline` styles it is a
  heading named by the text, so a screen reader can move from heading to heading. `live` keeps
  that role and adds the announcement: a live `Title` is still a heading, and any other live
  text is a label whose value is the text. A text with `name` is one label node whose value is the text and whose name
  is its label, whatever its style (a named `Title` is not a heading). Nothing is wrapped or
  hidden to do it, so the words are read once.

```rust
// From crates/framebind-gallery/src/list.rs.
text(move || subtitle.clone())
    .style(TypeRole::Caption)
    .color(ColorRole::OnSurfaceMuted)
    .max_lines(1)
```

`caption(content)` is a `Text` in `TypeRole::Caption` and `ColorRole::OnSurfaceMuted`, for a
line under a title or the note beside a field. It takes the other `Text` options (a later
`style` or `color` overrides its type or colour).

### `TextValue`

```rust
pub struct TextValue(/* private */);
impl From<&'static str> for TextValue
impl From<String> for TextValue
impl<F: Fn() -> String + 'static> From<F> for TextValue
impl TextValue {
    pub fn get(&self) -> String
    pub fn into_reader(self) -> Rc<dyn Fn() -> String>
}
```

The text argument of every widget that shows or names something (`text`, `button`,
`dialog`'s title, `Dialog::button`, `Icon::label`, `icon_button`, `Spinner::label`,
`ProgressBar::label`, `SwipeRow::button_label`, `TextField::placeholder`,
`TextField::reveal_label`, `TextField::reveal_text`, `TextField::reveal_blocked_text`, `snackbar`, `show_snackbar`,
`Snackbar::button`): each takes
`impl Into<TextValue>`. A snackbar reads a closure once, when it shows. The one text option
that is not a `TextValue` is `TextField::error`, whose message can be absent.

| Given | Stored | Follows signals |
| --- | --- | --- |
| `"Save"` (`&'static str`) | as given, not copied | no |
| a `String` | copied once into a shared `Rc<str>` | no |
| a closure `Fn() -> String` | the closure | yes: the binding runs again when a signal it read changes |

- **Cost:** a widget turns a fixed text into one reader closure; each run of a text binding
  makes one `String`. A fixed text reads no signal, so its binding runs once, at the build,
  and never per frame.
- **Borrowed text:** a `&str` that is not `'static`, or a `&String`, does not convert; pass
  `s.to_owned()` or `s.clone()`.
- **Inference:** a closure whose return type is left open (`|| "x".into()`, or a
  `collect()`) converts: the closure conversion is the only one that fits, so it returns a
  `String`. Because of that blanket conversion, no other generic `From<T>` can be added.
- **Not for secrets:** a `TextValue` is not wiped when it is dropped, and its text reaches the
  accessibility tree. A secret goes in a field whose `InputKind` holds a secret
  (`secret_field`).
- **`Debug`:** the kind and, for a fixed text, its length; never the text.
- **Outside widgets:** an outside widget takes `impl Into<TextValue>` and passes the value on
  to `text(..)` or another widget, or reads it: `get()` gives the current text (for a closure
  it calls the closure, so inside a binding it follows the signals the closure reads), and
  `into_reader()` turns the value into a closure to hand on to a binding, such as an accessibility
  label. Neither the text nor the closure is wiped.

```rust
text("Notes"); // fixed
text(format!("{n} notes")); // a String, fixed once made
text(move || format!("{} notes", count.get())); // follows the signal `count`
```

### `labelled` and `Labelled`

```rust
pub fn labelled(caption: impl Into<TextValue>, content: impl View + 'static) -> Labelled
impl Labelled {
    pub fn below(self) -> Self
}
```

A column with a `caption` line above `content`, `SPACE.xs` apart: a value under its name, such
as a device name under "Device". `Labelled::below` puts the caption under the
content.

- **Accessibility:** the caption is a label node of its own, read just before the content (just
  after with `below`). It is not merged into the content's node, because a widget cannot merge
  the semantics of any view it is given. The content keeps its own role and name.
- **Dark mode, font scale, bold text:** the caption follows them as any text does; nothing is
  rebuilt. It allocates nothing after the build (`a_labelled_view_at_rest_allocates_nothing`).

### `empty_state` and `EmptyState`

```rust
pub fn empty_state(title: impl Into<TextValue>) -> EmptyState
impl EmptyState {
    pub fn message(self, message: impl Into<TextValue>) -> Self
    pub fn icon(self, icon: IconData) -> Self
    pub fn button(self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self
}
```

What a screen or list shows when it has nothing in it: a column centred on both axes that grows
to fill its parent, with its parts `SPACE.s` apart and padded `SPACE.l`. From the top: the icon
(48 dp, `OnSurfaceMuted`), the title in `Headline` type, the message as a `caption`, and a
tonal button. Every part but the title is optional. The boxes of the parts are centred;
wrapped lines start at the start of their box, as `framebind-core` has no text alignment. The app
passes its own words.

`EmptyState::button(label, f)` has the arguments of `Dialog::button`; a later call replaces the
earlier, as the state has one button.

- **Accessibility:** the title is a heading, the message a label, the button a named button of
  at least `Controls::min_target` (48 dp at `Touch` in the default look) that taps, clicks and takes Enter and Space. The icon is decoration and has no node.
- **Dark mode, font scale, bold text:** all follow with no rebuild; at font scale 2 the title and
  message wrap inside the padding and their boxes stay centred. It allocates nothing after the build
  (`an_empty_state_at_rest_allocates_nothing`).

### `notice`, `Notice` and `NoticeTone`

```rust
pub fn notice(message: impl Into<TextValue>) -> Notice
impl Notice {
    pub fn tone(self, tone: NoticeTone) -> Self
    pub fn button(self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self
}
#[non_exhaustive]
pub enum NoticeTone { Info, Danger }
```

A message in a box, such as a sign-in error or a list that did not load: a row with the theme's
`radius.m` corners, padded `SPACE.m`, the message in `Body` type and an optional button at its
end, `SPACE.s` after the message. The message takes the room the button leaves and wraps onto as
many lines as it needs; it is never cut, and the button keeps its width. The app passes its own
words and shows and hides the notice itself, with `show_when`.

| `NoticeTone` | Box | Message | Button label |
| --- | --- | --- | --- |
| `Info` (default) | `Fill` | `OnSurface` | `Primary` |
| `Danger` | `DangerContainer` | `OnDangerContainer` | `OnDangerContainer` |

`Notice::button(label, f)` has the arguments of `Dialog::button`; a later call replaces the
earlier, as the notice has one button. It is a `button` with no container (`ButtonVariant::Plain`)
whose label takes the tone's colour and which presses to `FillPressed`, a step stronger than `Fill`,
so the press shows on either tone's box; it is drawn at the look's control height and tapped over
`Controls::min_target`.
In Glass an info notice's button label is `Primary` on `Fill`, as Glass's tonal buttons are: at
`Touch`, about 3.03:1 over a white `Surface` in light (3.95:1 in dark) and 2.31:1 while pressed,
on `FillPressed` (3.51:1 in dark). That is the `accent/fill` exception Glass records for its
buttons, under 4.5:1.

- **Accessibility:** the message is one `Role::Label` node whose value is the words, a polite
  live region: a screen reader speaks it when the notice appears and each time the words change,
  and not when they are set to the same words. No separate announcement is made, so it is spoken
  once. The button is a named button that taps, clicks and takes Enter and Space.
- **Dark mode, font scale, bold text:** all follow with no rebuild. It allocates nothing after the
  build (`a_notice_at_rest_allocates_nothing`); a message that follows signals makes one `String`
  each time its binding runs.

## Containers

### `Children`

```rust
pub trait Children {
    fn build_all(self, cx: &mut BuildCx) -> Vec<ElementId>;
}
```

A group of views built in order. `Children::build_all` builds each one and returns their root
elements. It is implemented for `Vec<V>` where `V: View`, and for tuples of 1 to 12 views
(each element may be a different type). A one-element tuple needs its trailing comma:
`scroll_view((column(..),))`.

### `row`, `column` and `Flex`

```rust
pub fn row<C: Children + 'static>(c: C) -> Flex
pub fn column<C: Children + 'static>(c: C) -> Flex
impl Flex {
    pub fn gap(self, dp: f32) -> Self
    pub fn padding(self, dp: f32) -> Self
    pub fn padding_xy(self, horizontal: f32, vertical: f32) -> Self
    pub fn align(self, a: Align) -> Self
    pub fn justify(self, j: Justify) -> Self
    pub fn wrap(self) -> Self
    pub fn grow(self, g: f32) -> Self
    pub fn aspect_ratio(self, ratio: f32) -> Self
    pub fn background(self, role: ColorRole) -> Self
    pub fn radius(self, dp: f32) -> Self
    pub fn shadow(self) -> Self
    pub fn safe_area(self) -> Self
}
```

`row` lays its children side by side; `column` stacks them top to bottom. Both return a
`Flex`, a flex box (see `docs/reference/framebind-layout.md` for the layout rules).

| Option | Default | Effect |
| --- | --- | --- |
| `Flex::gap` | 0 | Space between children, in dp. |
| `Flex::padding` | 0 | Padding on all four sides, in dp. |
| `Flex::padding_xy` | 0 | `horizontal` dp left and right, `vertical` dp top and bottom. Replaces any earlier `padding`. |
| `Flex::align` | `Align::Stretch` | Cross-axis alignment of the children. |
| `Flex::justify` | `Justify::Start` | Main-axis distribution of the children. |
| `Flex::wrap` | no wrap | A row's children wrap onto further lines (see below). Does nothing on a column. |
| `Flex::grow` | 0 | Share of the parent's free space this box takes on the parent's main axis. |
| `Flex::aspect_ratio` | none | Sizes the box by `ratio`, its width over its height: the side the layout sets (the width a column stretches it to, the width a row grows it to) gives the other. The box is not stretched across its parent; that side follows the ratio too. A ratio that is not finite or not above 0 is ignored. The rules: `LayoutStyle::aspect_ratio` in [`framebind-layout.md`](framebind-layout.md#aspect-ratio). |
| `Flex::background` | none | Fills the box with a theme colour. |
| `Flex::material` | none | Makes the box of what the look makes a `MaterialRole` of (`Bar`, `Floating`, `Sheet` or `Card`): a solid fill, or a glass's `fallback` fill with its `border`. It replaces `background` and follows a look or display-setting change with no rebuild. |
| `Flex::radius` | 0 | Corner radius in dp; on a `card` it replaces the level's. |
| `Flex::shadow` | none | The raised level's shadow of the theme around the box (`Theme::levels.raised.shadow`): the menu's E2 shadow under the default look; it follows the look and a `theme_override`, and a look whose raised level has none draws none. |
| `Flex::safe_area` | off | Pads the box by `Env::safe_area` (the space the system bars and the keyboard cover on each side), on top of its own `padding`. A change of the bars or the keyboard lays the box out again with no rebuild. A `background` fills the padded part under the bars too. The area includes the keyboard, so no second inset is needed. Apply it once, at the app's root: a nested box with it adds the whole area again. |

**Wrapping.** With `wrap`, a row's children go onto further lines, in order, when they do not
fit its width. The gap applies between children on a line and between lines. Each line is as
tall as its tallest child. `align` and `justify` place children within their own line. The row
grows as tall as its lines. A child wider than the row gets a line of its own.

A `Flex` without a background, radius or shadow paints nothing and adds no visual binding. It
has no accessibility node of its own; its children are read in order.

```rust
// From crates/framebind-gallery/src/widgets.rs.
row((
    icon(icons::STAR).label(|| "Star".to_owned()),
    icon_button(icons::PLUS, || "Add".to_owned()).on_tap(tap),
))
.align(Align::Center)
.wrap()
.gap(SPACE.s)
```

### `card`

```rust
pub fn card<C: Children + 'static>(c: C) -> Flex
```

A card: a `column` that draws the look's `Card` material at its `card` level (in the default
look `Surface`, 16 dp corners, a 1 dp `Separator` line and no shadow), with `SPACE.l` padding and its
children `SPACE.s` apart. It is a `Flex`, so every `Flex` option applies afterwards
(`card((..)).gap(SPACE.l)` sets another gap); a `background`, `material`, `radius` or `shadow` set
on it replaces the look's.

### `spacer`

```rust
pub fn spacer() -> impl View
```

Empty space with `grow: 1.0`: it takes the space its siblings leave on the main axis.
Accessibility services skip it.

### `divider`

```rust
pub fn divider() -> impl View
```

A line in `ColorRole::Separator`, `Controls::separator_width` tall (1 dp in the default look), as wide (in a column) as its parent allows, that never
shrinks. Accessibility services skip it.

### `show_when`

```rust
pub fn show_when<V: View + 'static>(
    cond: impl Fn() -> bool + 'static,
    make: impl Fn() -> V + 'static,
) -> impl View
```

Builds the child `make` returns while `cond` is true, and holds nothing while it is false.
`cond` runs in a `memo`: it follows every signal it reads, but `make` runs again, and the
child is built or disposed, only when the answer changes. A signal `make` reads while it
builds does not rebuild the child; read signals in the child's own bindings. Hiding disposes
the child's scope, so showing it again starts from a fresh child.

While the answer is false the view is an absolutely placed box of no size, which a parent's
flow skips: a column's `gap` does not count the empty slot. While it is true the view is a
plain column around the child, so a `grow` the child asks for stops at that column. It has no
accessibility node. It allocates nothing while the answer stays the same
(`show_when_at_rest_allocates_nothing`).

```rust
// From crates/framebind-gallery/src/widgets.rs.
show_when(move || spinning.get(), || spinner().text("Loading…"))
```

### `width_layout` and `WidthLayout`

```rust
pub fn width_layout<V: View + 'static>(make: impl Fn(WidthClass) -> V + 'static) -> WidthLayout
impl WidthLayout {
    pub fn grow(self, g: f32) -> Self
}
```

Builds the child `make` returns for the window's width class (`WindowSize::width_class`,
Material 3's five classes), and builds it again only when the class changes. The class is a
`memo` of `Env::window_size`, read by the binding that builds the child, so a resize within one
class rebuilds nothing and costs the heap operations of the builder's box and of that memo, no
more (`a_within_class_resize_costs_the_recipes_memo`). A class change disposes the old child
before any reader of the window size inside it runs again, so no part of a child sees a width
outside its class (`a_class_change_reaches_no_old_child`). `make` runs untracked: a signal it
reads while it builds does not rebuild the child, so read signals in the child's own bindings.
Dark mode, the font scale and bold text reach the child through those bindings, with no
rebuild.

A rebuild disposes the old child's scope, with its signals, bindings, handlers and timers
(`a_class_change_disposes_the_old_child`): keep state that must outlive a class change in
signals made outside `make`, and read them in the child's bindings, as the doc-test on
`width_layout` does. A focused element the rebuild removes loses the keyboard focus, as any
removed element does (core sets the focus to nothing after the flush), and the next Tab starts
from the first focus stop; a screen reader's focus goes to the window, and a focus outside the
builder stays. The first build sees a window of 0 by 0, which is `Compact`, so an app that
starts in a wider window builds its child twice.

The view is a plain column around the child: a generic container in the accessibility tree,
as every plain box is, with no role or label of its own. A `grow` the child asks for stops at
that column unless `WidthLayout::grow` gives the column a share of its parent's space too.
It asks for no frame at rest.

A count made outside `make` keeps its value when the class changes (the doc-test on
`width_layout`):

```rust
fn tally() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        // Outside `make`: a class change does not reset it.
        let taps = signal(0_u32);
        width_layout(move |class| {
            let shown = text(move || format!("Taps: {}", taps.get()));
            let add = button("Add").on_tap(move || taps.set(taps.get_untracked() + 1));
            if class >= WidthClass::Medium {
                row((shown, add))
            } else {
                column((shown, add))
            }
        })
        .build(cx)
    }
}
```

## Buttons

### `button`, `Button` and `ButtonVariant`

```rust
pub fn button(label: impl Into<TextValue>) -> Button
impl Button {
    pub fn variant(self, v: ButtonVariant) -> Self
    pub fn on_tap(self, f: impl FnMut() + 'static) -> Self
    pub fn selected(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ButtonVariant { #[default] Filled, Tonal, Plain, Danger }
```

A button with a one-line label (`TypeRole::Label`, cut with an ellipsis if too long),
`SPACE.l` side padding, `Controls::control_height` tall (44 dp at `Touch` in the default look, tapped over the 48 dp `Controls::min_target` through a hit outset), corners from `Controls::button_shape` (12 dp in the default look), label centred.

| Option | Default | Effect |
| --- | --- | --- |
| `Button::variant` | `ButtonVariant::Filled` | How strongly it stands out. |
| `Button::on_tap` | none | Called when a press ends on the button (and on an accessibility click, Enter or Space). |
| `Button::selected` | not reported | Tells accessibility services whether this is the chosen button of a set, following what `f` reads. Changes nothing on screen. |
| `Button::enabled` | always enabled (given an `on_tap`) | Enabled while the value reads true: a `Signal<bool>` the app writes, or a `Memo<bool>` derived from others ("both fields are filled in and no request is running"). While false it runs nothing on any path: a touch neither taps it nor shows the pressed colour, Enter and Space go to the system, an accessibility click is refused; Tab skips it and a screen reader is told it is disabled. Drawn at 38 % opacity (container and label). Changing the value rebuilds nothing. The button hands the value to `BuildCx::bind_enabled` and marks itself `Semantics::disabled`. |

| `ButtonVariant` | Resting container | Pressed container | Label colour |
| --- | --- | --- | --- |
| `Filled` (default) | `PrimaryFill` | `PrimaryPressed` | `OnPrimary` |
| `Tonal` | `Controls::tonal_fill` (`Surface` in the default look's light theme, `Fill` in its dark one) | `Outline` | `Controls::tinted_ink` (`Primary`) |
| `Plain` | none (transparent) | `SurfacePressed` | `Primary` |
| `Danger` | `DangerFill` | `DangerPressed` | `OnDanger` |

- **Pressed:** the pressed container shows while a finger is down.
- **Hover:** under a mouse pointer, over 120 ms, a `Plain` button fills with `Hover`, a `Tonal` one with
  `Hover` over its fill, and a `Danger` one with `DangerHover`. A `Filled` button goes half way to its
  pressed fill, and so does a `Tonal` one that rests on `Fill` (the default look's dark theme, and
  Glass), so its hover never passes its press. A button of a dialog, a menu or a notice goes half
  way to `FillPressed`, its pressed fill there. A press replaces it, and a button that is
  disabled or has no `on_tap` shows none.
- **Border:** a tonal button draws a `Controls::border_width` hairline in `Outline`, and a danger button one in `DangerPressed`; the default look's width is 1 dp, and the other variants have none.
- **Focused:** the look's focus ring while it has the keyboard focus: `Focus`, at `Controls::focus_ring_width` and `focus_ring_offset`, with a gap where `focus_ring_gap` is true, in `Surface`, or in the fill of the dialog, the menu or the notice the button belongs to.
- **Disabled:** `Button::enabled` with a false value dims the button to 38 % opacity (the
  same `DISABLED_OPACITY` as `IconButton`, in the theme's colours, so it follows dark mode)
  and stops it on every path. A button without `on_tap` and without `enabled` is disabled for
  accessibility services only: it keeps its look (not dimmed) and still shows the pressed
  colour under a finger. A button with `enabled` but no `on_tap` is disabled for accessibility
  services always, and dimmed only while the value is false.
- **Focus while disabled:** a button that holds the keyboard focus when it becomes disabled
  keeps a dimmed focus ring until Tab or a touch moves the focus.
- **Font scale 2:** the label doubles; the button grows taller than 48 dp when the label needs it.
- **Accessibility:** role button, named by its label (the label text is not read a second
  time); `selected` when given.

```rust
// From crates/framebind-gallery/src/widgets.rs.
button(|| "Spinner".to_owned())
    .variant(ButtonVariant::Tonal)
    .on_tap(move || spinning.set(!spinning.get_untracked()))
    .selected(move || spinning.get())
```

## Segmented control

### `segmented`, `Segmented`, `segment` and `Segment`

```rust
pub const MAX_SEGMENTS: usize = 6;
pub fn segment(label: impl Into<TextValue>) -> Segment
impl Segment {
    pub fn icon(self, icon: IconData) -> Self
    pub fn icon_only(self) -> Self
}
pub fn segmented(items: impl IntoIterator<Item = Segment>) -> Segmented
impl Segmented {
    pub fn selected(self, f: impl Fn() -> usize + 'static) -> Self
    pub fn on_change(self, f: impl FnMut(usize) + 'static) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}
```

A row of equal-width segments, one chosen, with a thumb under the chosen one. It fills the width its
parent gives it (it stretches in a column). It keeps no choice of its own: `selected` gives the
index of the chosen segment (an index past the last chooses none, and no thumb is drawn), and
`on_change` is where the app writes a new one. It is not called for the chosen segment. At most
`MAX_SEGMENTS` segments are shown; the rest are ignored. Without `on_change` the segments are
disabled. `icon` draws an icon of 16 dp before the label; `icon_only` draws the icon alone, and the
label stays the segment's name for accessibility services.

The look decides the shape through `Controls::segmented`, `Levels::lift` and three roles. The track
is `SegmentTrack` with the optional line, its corners the look's button radius (limited to half the
height); the thumb is `SegmentThumb`, `Levels::lift`'s line and shadow, and the track's radius less
the thumb inset. Labels are the `Label` type: `OnSurface` while chosen and `OnSegmentTrack` while
not, and at `SegmentedStyle::selected_weight` while chosen where the look sets one (Glass: 600), so
a change of choice lays out two labels again once. The track is `track_height` tall, taller where
the text needs it (font scale, bold text). Under a mouse pointer a segment that is not chosen fills
with `Hover` in the thumb's shape and its label goes to `OnSurface`. Each segment reaches `Controls::tap_height` vertically
through a hit outset. The thumb is drawn in a canvas that fills the track, so its shadow is cut at
the track's edge.

The thumb slides with a spring (stiffness 2000, damping 0.85, at rest in about 220 ms) or, while
`Env::reduce_motion` is true, in 120 ms with no overshoot. Only the slide in use runs, and a settled
control asks for no frame. A disabled control is drawn at 0.5 opacity.

To accessibility services it is a radio group (`Role::RadioGroup`) named by `label`, with the number
of segments as its `set_size`, holding one radio (`Role::Radio`) per segment with its label,
`toggled` (whether it is the chosen one) and its `position`. The segments are one Tab stop (a core
focus group): Tab enters at the chosen segment, or the first when none is chosen, and leaves in one
step; the arrow keys move between the segments and stop at the ends; Enter or Space chooses the one
with the focus.

```rust
// From crates/framebind-gallery/src/home.rs.
segmented(THEME_MODES.map(|(_, name)| segment(name)))
    .selected(move || mode_index())
    .on_change(move |i| chosen.set(THEME_MODES[i].0.dark_override()))
    .label("Theme choice")
```

## Switch

### `switch`, `Switch`, `switch_row` and `SwitchRow`

```rust
pub fn switch(label: impl Into<TextValue>) -> Switch
impl Switch {
    pub fn toggled(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn on_change(self, f: impl FnMut(bool) + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}
pub fn switch_row(title: impl Into<TextValue>) -> SwitchRow
impl SwitchRow {
    pub fn subtitle(self, subtitle: impl Into<TextValue>) -> Self
    pub fn toggled(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn on_change(self, f: impl FnMut(bool) + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}
```

An on and off control: a track with a knob. It keeps no state of its own: `toggled` gives the value
and `on_change` receives the new one (the opposite of what `toggled` reads) after a tap, an
accessibility click, or Enter or Space on the focused control. Without `on_change` it is disabled
and drawn dimmed. `enabled` is as `Button::enabled` (touch, keys and accessibility clicks do
nothing while it is false); a disabled switch is drawn at 0.45 opacity.

`switch_row` is a row of the list's height (`ListStyle::one_line_height`, or `two_line_height` with
a subtitle) with a `Body` title at weight 500, an optional `Caption` subtitle in `OnSurfaceMuted`,
and the switch at its end. The whole row is the control: a tap anywhere on it toggles, and it is one
focus stop and one accessibility node. Alone it draws no fill and no line; under a mouse
pointer it fills with `Hover`, and while pressed with `FillPressed`. The row grows with its text at a large font scale (4 dp of padding above and
below the text), and its focus ring hugs the row.

The look sizes the control through `Controls::switch` (`SwitchStyle`): `track_width` and
`track_height`, a knob `knob_width` wide and as tall as the track less two `knob_inset`s, widening
by `press_widen` while pressed toward where it is going (the edge it leaves stays), and a
`knob_shadow` under it. Colours: `SwitchOff` or `SwitchOn` for the track (the `Track` shape), the
`SwitchKnob` knob (the style's `on_knob_role` on the on track). A control smaller than `Controls::min_target` is tapped over that target through
a hit outset on the sides where it is smaller (Soft at `Touch`: a 44 x 26 track in a 48 dp target).
The knob is drawn in a canvas that fills the track, so its shadow is cut at the track's edge.

With `Controls::toggle_shape` set to `ToggleShape::Checkbox` (no bundled look sets it; Glass at
`Compact` draws a 36 x 16 mini switch) the control is a box of `track_width` by `track_height` with a 4 dp corner radius: off, `Surface` (`SurfacePressed`
while pressed) with a 1 dp `FieldBorder` line; on, `ControlAccent` (`PrimaryPressed` while pressed)
with a `SwitchKnob` check, which appears at once.

The knob slides with a spring (stiffness 900, damping 0.85, at rest in about 220 ms) or, while
`Env::reduce_motion` is true, in 120 ms with no overshoot. Only the slide in use runs, and a settled
control asks for no frame. Under a mouse pointer the off track of a `switch` goes to `SwitchOffHover`
and its empty box to `Hover` over `Surface`; an on one does not change.

To accessibility services the switch is one `Role::Switch` named by its label, with `toggled`; the
row is one `Role::Switch` named by its title, with the subtitle as its value (`Semantics` has no
hint field, so a service reads it after the name). The knob and the texts are hidden.

```rust
// From crates/framebind-gallery/src/control_states/switch/mod.rs.
switch_row("Reduce motion")
    .subtitle("Shorter, simpler transitions")
    .toggled(move || reduce.get())
    .on_change(move |on| reduce.set(on))
```

## Checkbox

### `checkbox` and `Checkbox`

```rust
pub fn checkbox(label: impl Into<TextValue>) -> Checkbox
impl Checkbox {
    pub fn toggled(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn mixed(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn on_change(self, f: impl FnMut(bool) + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
    pub fn box_only(self) -> Self
}
```

A box that is empty, checked or mixed, with its label beside it in `Body` and `OnSurface`. It
keeps no state of its own: `toggled` gives the value, `mixed` says the box stands for a set of
which only some items are checked, and `on_change` receives the new value after a tap, an
accessibility click, or Enter or Space on the focused checkbox: the opposite of what `toggled`
reads, and `true` for a mixed box. Without `on_change` it is disabled. `enabled` is as
`Button::enabled`; a disabled checkbox, box and label, is drawn at 0.45 opacity.

The box and the label make one line: one target at least `Controls::min_target` tall and wide,
one focus stop and one accessibility node, with a tap anywhere on it toggling. The label takes
what the box leaves and wraps, so the line grows at a large font scale. The focus ring is the
look's (`focus_ring_width`, `focus_ring_offset`, `focus_ring_gap`) around the line, with the
theme's small radius. `box_only()` draws the box alone, with the label as its name for services:
the box is then the root, its ring hugs the box, and a hit outset reaches the smallest target.

The look sizes the box through `Controls::checkbox` (`CheckboxStyle`): `box_size`, `radius`, and
for an empty box a `line_width` border in `border_role` (no border when it is 0) on `Surface`.
Checked or mixed, the box fills with `ControlAccent` and holds a mark in `mark_role` (`SwitchKnob` by default) `mark_inset`
inside its edge: Lucide's `check`, or `minus` while mixed (mixed wins over `toggled`). Pressed, an
empty box is `FillPressed` and a filled one `PrimaryPressed`. Under the pointer an empty box goes to
`Hover` over `Surface` with an `OnSurface` border in 120 ms; a filled one does not change. The mark appears at once, with no
motion, and a toggle rebuilds nothing.

To accessibility services the checkbox is one `Role::Checkbox` named by its label, with `toggled`
and `mixed` (AccessKit's `Toggled::Mixed`); the label's text and the mark are hidden.

```rust
// From crates/framebind-gallery/src/control_states/checkbox/mod.rs: "All reminders" over three
// items, checked when all are and mixed when some are.
checkbox("All reminders")
    .toggled(move || checked() == items.len())
    .mixed(move || (1..items.len()).contains(&checked()))
    .on_change(move |next| items.iter().for_each(|item| item.set(next)))
```

## Expander

### `expander` and `Expander`

```rust
pub fn expander<V: View + 'static>(
    title: impl Into<TextValue>,
    body: impl Fn() -> V + 'static,
) -> Expander
impl Expander {
    pub fn expanded(self, state: Signal<bool>) -> Self
}
```

A disclosure: a row with a chevron and `title` in `Body` at weight 500 and `OnSurface`, and under
it the view `body` returns, shown while the expander is open. `body` runs each time it opens, untracked, as `show_when`'s child does,
and what it built is disposed when it closes, so a closed expander holds none of the body's
elements; state that must outlive a close lives in a signal made outside `body`. Without
`expanded` it keeps its own state, closed at start; `expanded(state)` reads and writes the app's
signal instead.

The row has the list's one-line height, at least `Controls::min_target`, `row_padding` at the sides and `leading_gap` between the
chevron and the title (`Controls::list`). At rest it has no fill; under the pointer it goes to
`Hover`, pressed to `FillPressed`, and its focus ring hugs it. A tap or a click on the row, and
Enter or Space while it has the focus, toggle it; Right opens a closed one and Left closes an open
one, with no modifier held, and an arrow toward the state it is in goes on as a focus move. The
chevron is a 16 dp canvas stroke in `OnSurfaceMuted`: it points right while closed and turns
a quarter turn down over 150 ms (ease out) to open, at once while `Env::reduce_motion` is true. A
toggle rebuilds only the body, and a settled chevron asks for no frame.

To accessibility services the row is one `Role::Button` named by `title`, with
`Semantics::expanded`. No host exposes the state or the actions; the row works through Click. The title is read once, from the
row's node. The body's elements are read in their own nodes after it.

```rust
// From crates/framebind-gallery/src/desktop/expanders.rs.
let details = signal(false);
expander("Details", || text("Created on 12 December")).expanded(details)
```

## Radio group

### `radio_group`, `RadioGroup`, `radio` and `Radio`

```rust
pub const MAX_RADIOS: usize = 16;
pub fn radio_group(items: impl IntoIterator<Item = Radio>) -> RadioGroup
impl RadioGroup {
    pub fn selected(self, f: impl Fn() -> Option<usize> + 'static) -> Self
    pub fn on_change(self, f: impl FnMut(usize) + 'static) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}
pub fn radio(label: impl Into<TextValue>) -> Radio
impl Radio {
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}
```

A column of radios with at most one chosen. Each radio is a row of a ring and its label in `Body`
and `OnSurface`; the radios after the `MAX_RADIOS`th are left out. The group keeps no choice of
its own: `selected` gives the index (`None`, or an index past the last radio, chooses none, as a
form's first state) and `on_change` receives the index of a radio that is tapped, clicked by a
screen reader, or activated with Enter or Space. It is not called for the radio already chosen.
Without `on_change` the group is disabled. `RadioGroup::enabled` is as `Button::enabled` for every
radio; `Radio::enabled` is the same for one, which is skipped by Tab and the arrow keys and
refuses touch, Enter, Space and the accessibility click. A disabled radio, ring and label, is drawn
at 0.45 opacity.

Each row is one target at least `Controls::min_target` tall and wide, one focus stop in the group
and one accessibility node, with a tap anywhere on it choosing the radio. The label takes what the
ring leaves and wraps. The focus ring is the look's around the row, with the theme's small radius.
The group is one Tab stop (a focus group): Tab enters at the chosen radio, else at the first, and
leaves in one step; the arrow keys move between the radios and stop at the ends; they move the
focus and do not choose.

The look sizes the ring through `Controls::radio` (`RadioStyle`): `size`, a `line_width` border in
`border_role` for an empty ring (on `Surface`), and `dot_size`. The chosen radio's ring fills with
`ControlAccent`, has no border, and holds a dot in `mark_role` (`SwitchKnob` by default) in its centre; the dot appears at
once, with no motion. Pressed, an empty ring is `FillPressed` and a chosen one `PrimaryPressed`.
Under the pointer an empty ring goes to `Hover` over `Surface` with an `OnSurface` border in 120 ms; a
chosen one does not change. Pressed and hover show only while the radio and its group take input. A choice rebuilds
nothing, and each row reruns its bindings only when its own state changes.

To accessibility services the group is one `Role::RadioGroup` named by `label`, with the number of
radios as its `set_size`, holding one `Role::Radio` per row with its label, `toggled` (chosen or
not) and `position`; the label's text and the dot are hidden. On Apple a chosen radio reads as
selected, with no toggle value.

```rust
// Three radios, the second chosen at the start.
radio_group([radio("Daily"), radio("Weekly"), radio("Monthly")])
    .selected(move || choice.get())
    .on_change(move |index| choice.set(Some(index)))
    .label("Repeat")
```

## Slider

### `slider` and `Slider`

```rust
pub fn slider(label: impl Into<TextValue>) -> Slider
impl Slider {
    pub fn value(self, f: impl Fn() -> f32 + 'static) -> Self
    pub fn on_change(self, f: impl FnMut(f32) + 'static) -> Self
    pub fn on_change_end(self, f: impl FnMut(f32) + 'static) -> Self
    pub fn range(self, min: f32, max: f32) -> Self
    pub fn step(self, step: f32) -> Self
    pub fn value_text(self, f: impl Fn(f32) -> String + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}
```

One thumb on a horizontal track, as wide as its parent gives it (a column stretches it), for a
value from 0 to 1, or between the ends of `range`. The slider keeps no value of its own: `value`
gives it (at the minimum without it), and `on_change` receives each new value, where the app
writes it. Without `on_change` the slider is disabled. `enabled` is as `Button::enabled`: while it
reads false a touch, the keys and a service do nothing, and the slider is drawn at 0.45 opacity.
The slider draws no text: `label` is its name for accessibility services, and an app writes its
own caption or value line.

**The value.** The value `value` reads is clamped into the range and snapped to the step; a value
that is not finite reads as the minimum. With `step`, every value is `min + k * step` for a whole
`k`, or the maximum where that is nearer, so the maximum is always reachable; without it the slider
is continuous. `range` panics when an end is not finite, `min` is not below `max`, or `max - min` is
too large for an `f32`, and `step` when the step is not finite or not above 0. A step larger than
the range leaves the two ends as the only values. A key or a service moves one step, or a twentieth of
the range with no step; Page Up and Page Down move a tenth, and
a page that would snap back to where it was moves one step that way instead, so every key moves
the value while there is room; a service's set value less than a page away snaps to the nearest
value. A page key moves nothing only where a tenth of the range is smaller than the gap between
`f32` values at that size (10,000,000 to 10,000,002, for one). One step down from a maximum off the steps goes to the last step.

**Calls.** `on_change` is called with each new snapped value: once for each step a drag reaches
(not for each move), and once for a tap, a key or a service action that changes the value.
`on_change_end` is called once when a move ends, with the last value reported (or the value as
it was): at the release or the cancel of a drag, after a tap, and after each key and each service
action, a key at an end included. A drag the slider is disabled during stops with no call.

**Touch.** A tap on the track moves the value there when the finger lifts (a press held still
shows the grown thumb where it is); a drag that starts sideways moves it with
the finger from its first step, and one that starts more up or down than sideways is left to the
scroll view around the slider (the pan's axis rule). The point is clamped to the track: the
thumb's centre travels from half a thumb in from the start to half a thumb in from the end. The
touch area reaches past the slider's box to the look's `min_target` around the thumb at either
end, and above and below a slider drawn shorter than the target (Glass).

**Keys and services.** The slider is a Tab stop. It is adjustable (`BuildCx::on_adjust`): Right
and Up step up, Left and Down step down, Home and End go to the ends, Page Up and Page Down move a
tenth; a service's increment, decrement and set value reach the same handler. Enter, Space and a
service's click do nothing: the node offers no click.

**Look.** The look sizes and colours it through `Controls::slider` (`SliderStyle`): the slider is
`height` tall, or `min_target` for 0; the track is `track_height` tall across the whole width in
`track_role`, with the part up to the thumb's centre in `ControlAccent`; the thumb is
`thumb_width` by `thumb_height` in `thumb_role` with `thumb_shadow` under it, a disc or a
capsule. While pressed or dragged the thumb grows by `thumb_pressed_height - thumb_height` both
ways; under the pointer a halo in `AccentTint` 6 dp wider than the thumb on each side shows
around it. Pressed and hover show only while the slider takes input. The focus ring is the look's
around the whole slider, with the theme's small radius. One canvas draws the track; a second, with
room for the halo, the shadow and the pressed thumb, draws the thumb and moves with the value, so
nothing is cut at the slider's edge (an ancestor that clips still cuts it). A move or a look change
rebuilds nothing.

To accessibility services it is one `Role::Slider` named by `label`, with the spoken value as
its `value` (`value_text` of the value, or a whole percent of the range, "40%"), and its `range`:
the value, the ends and the step a key moves. The track and the thumb have no node.

```rust
// A volume from 0 to 1, and a rating from 0 to 10 by 1.
slider("Volume")
    .value(move || volume.get())
    .on_change(move |v| volume.set(v))
    .on_change_end(move |v| save(v));
slider("Rating")
    .range(0.0, 10.0)
    .step(1.0)
    .value(move || rating.get())
    .on_change(move |v| rating.set(v))
```

## Grouped list

### `list_section`, `list_row`, `list_row_height` and their builders

```rust
pub fn list_section(label: impl Into<TextValue>, rows: impl Children + 'static) -> ListSection
impl ListSection {
    pub fn count(self, count: impl Into<TextValue>) -> Self
}
pub fn list_row(title: impl Into<TextValue>) -> ListRow
impl ListRow {
    pub fn subtitle(self, subtitle: impl Into<TextValue>) -> Self
    pub fn value(self, value: impl Into<TextValue>) -> Self
    pub fn chevron(self) -> Self
    pub fn icon(self, icon: IconData, tile: ColorRole) -> Self
    pub fn leading(self, view: impl View + 'static) -> Self
    pub fn selected(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn on_tap(self, f: impl FnMut() + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn truncate(self) -> Self
    pub fn end_check(self, on: bool) -> Self
}
pub fn list_row_height(theme: &Theme, font_scale: f32, lines: usize) -> f32
```

A section is a labelled group of rows. The label (caption type, weight 500) and the optional count
sit above the group in `OnSurfaceMuted`, 4 dp in from the group's edge, with `ListStyle::section_gap`
above and 8 dp below. The group is the card material at the card level (`Levels::card`: Soft a
1 dp `Separator` line and radius 16, Glass radius 26 and no line or shadow), clipped to its box. A
separator, `Controls::separator_width` tall in `Separator`, runs between two rows from where the text
of the row below starts to the group's end: `ListStyle::row_padding`, the leading part and
`ListStyle::leading_gap` after a row with an icon tile (`leading_size`) or a leading view
(`avatar_size`), and `ListStyle::separator_inset` after any other child, such as a `switch_row`.
There is none after the last row. The first and last rows take the group's radius on their outer
corners, so a pressed or selected row does not paint over the rounded edge. A row in no section has square corners. The rows are built with
the section: a row added later has no place in it.

A row has, from the start: the icon tile (`icon`: the icon in `OnTile` at 18 dp, 13 dp in a tile
under 28 dp, on a tile of `ListStyle::leading_size` filled with the tile role, corner
`tile_radius`, and the tile line; Soft draws every tile role as `Fill`) or a view (`leading`, in a
square slot of `avatar_size`); the title (body type at weight 500, `OnSurface`) with the subtitle
under it (caption type, `OnSurfaceMuted`); the value (caption type, `OnSurfaceMuted`, one line); a
16 dp chevron in `OnSurfaceFaint`; and, for a row that has `selected`, a 16 dp check in `Primary`
that is clear while the row is not selected, so the layout does not move. Texts and the group's
count are `OnSurfaceMuted`, not the faint colour, which is under 3:1 and carries no information.
Rows are `ListStyle::one_line_height` or `two_line_height` (with a subtitle) tall at least, 4 dp of
padding above and below the text, and grow with the text at a large font scale; a long title wraps
unless `truncate` cuts each text to one line with an ellipsis.

`end_check(false)` takes the end check out of a selectable row: none is drawn and no room is kept for
it on any row, so the value and the chevron sit at `ListStyle::row_padding`. The tint, the pressed
tint and the node's selected flag stay. It is for a row whose leading view shows the choice, such as
an `avatar` with `Avatar::selected`. It is on by default.

Fills: none at rest; `Hover` under a mouse pointer; `FillPressed` while pressed; `AccentTint` while
selected and `AccentTintStrong` while selected and hovered or pressed. `enabled` is as `Button::enabled`, and draws the
texts in `OnSurfaceFaint` and the leading part at half opacity. A row without `on_tap` is plain
text: no touch, no press or hover fill, no focus stop. The focus ring hugs the row (offset 0) and is clipped
to the group.

To accessibility services a section is a `Role::List` named by its label with as many items as it
has children; the visible label and count are not read again. A row is a `Role::ListItem`, tappable or
not (a tap is its click action; AccessKit offers a click on any role). It is named by its title or by
`label`, which replaces the name and keeps the role, the position and the set size, for a row that
shows "top" and is called "S2 Card feed: top". Its value is the subtitle and the value joined by a
comma ("10,000 rows, 10,000"), or the one it has. In a section it carries its position and the set
size; alone it carries neither. `selected` sets the node's selected flag. The leading part, the
texts, the chevron and the check are not nodes. A row in a `virtual_list` sits inside that list's
own item node.

`list_row_height(theme, font_scale, lines)` is the height of a `truncate`d row of 1 or 2 lines at
`Env::font_scale`: the look's row height (never under `Controls::min_target`) or the lines of the
body and caption types at the font scale plus the padding, whichever is more. A `virtual_list` of
such rows takes it as its row height and is built again when the font scale changes.

```rust
// From crates/framebind-gallery/src/control_states/grouped_list/mod.rs.
list_section("States", vec![
    list_row("Rest")
        .subtitle("Tile, subtitle, value, chevron")
        .chevron()
        .icon_tile(icons::LIST, ColorRole::TileOrange)
        .on_tap(move || taps.set(taps.get_untracked() + 1)),
]).count("4")
```

## Avatar

### `avatar` and `Avatar`

```rust
pub fn avatar(initials: impl Into<TextValue>) -> Avatar
impl Avatar {
    pub fn selected(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn picture(self, image: Image) -> Self
}
```

A circle of `ListStyle::avatar_size` (40 dp at `Touch` and 22 dp at `Compact`, in both looks) that
holds the app's initials, usually two letters. At rest it is a `Fill` disc with a `Controls::separator_width`
line in `Separator`, the initials in `OnSurfaceMuted` at weight 600 (14 dp, 11 dp in a circle under
32 dp, before the font scale). While `selected` reads true the disc and its line are `PrimaryFill` and
a check in `OnPrimary`, half the circle's side, takes the initials' place. No role is new, and both
looks draw the same roles with their own values (Glass: a 0.5 dp line, its own `Fill` and accent).

The circle keeps its size at a large font scale: the initials grow with it and the circle's box cuts
them. When they no longer fit the width (at about 3 times) the second letter wraps below the first and
is cut away, so no ellipsis shows. A change of theme, look, density or selection changes the paint and
rebuilds nothing.

With `picture` the circle shows an `Image` (`framebind-core`) over the disc, cropped to fill it
(`ImageFit::Cover`) and as round as the disc. The initials show while the picture loads and when it
fails, and go once it is shown. While `selected` reads true the picture is hidden and the check on
its `PrimaryFill` disc takes its place. The picture is not read by accessibility services.

The avatar is not tappable and has no hover, pressed, focus or disabled state: the row that holds it
has them. To accessibility services it is hidden, because the row's name says who it is; with
`label` it is a `Role::Image` named by the label, and the initials and the check are not read. In a
row it goes in `ListRow::leading`, which gives it a square slot of the same size and hides the slot.

```rust
// From crates/framebind-gallery/src/control_states/avatar/mod.rs.
list_row("Ana Brown")
    .leading(avatar("AB").selected(move || chosen.get()))
    .selected(move || chosen.get())
```

## Text fields

A text field edits an `EditBuffer` (from `framebind-text`, re-exported by `framebind-core`) held in a
`Signal<EditBuffer>`. The app owns the buffer; the field reads and edits it. If the buffer's
scope is disposed before the field, the field shows nothing and does nothing; it never panics.

### `text_field`, `secret_field` and `TextField`

```rust
pub fn text_field(buffer: Signal<EditBuffer>) -> TextField
pub fn secret_field(buffer: Signal<EditBuffer>) -> TextField
impl TextField {
    pub fn placeholder(self, s: impl Into<TextValue>) -> Self
    pub fn multiline(self, min_lines: u32, max_lines: Option<u32>) -> Self
    pub fn kind(self, k: InputKind) -> Self
    pub fn capitalize(self, c: Capitalize) -> Self
    pub fn on_enter(self, a: EnterAction, f: impl FnMut() + 'static) -> Self
    pub fn on_change(self, f: impl FnMut(&str) + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
    pub fn error(self, message: impl Fn() -> Option<String> + 'static) -> Self
    pub fn focus_handle(self, handle: &FocusHandle) -> Self
    pub fn allow_copy(self, allowed: bool) -> Self
    pub fn accept(self, f: impl Fn(char) -> bool + 'static) -> Self
    pub fn max_chars(self, n: usize) -> Self
    pub fn read_only(self, read_only: impl Fn() -> bool + 'static) -> Self
    pub fn autofill(self, hint: AutofillHint) -> Self
    pub fn reveal_label(self, label: impl Into<TextValue>) -> Self   // secret fields
    pub fn reveal_text(self, show: impl Into<TextValue>, hide: impl Into<TextValue>) -> Self   // secret fields
    pub fn reveal_blocked_text(self, reason: impl Into<TextValue>) -> Self   // secret fields
}
```

| Option | Default | Effect |
| --- | --- | --- |
| `TextField::placeholder` | none | Shown in `OnSurfaceMuted` while the field is empty. Also the field's accessible name and hint (an empty text gives no name). A closure follows the signals it reads, so a translated placeholder changes with the language, with no rebuild. A `&str` that is not `'static` does not convert: pass `s.to_owned()`. |
| `TextField::multiline` | one line | Text wraps, Enter types a newline, the field grows from `min_lines` (raised to at least 1) to `max_lines` (`None`: no limit; raised to at least `min_lines`), then scrolls itself to follow the caret. |
| `TextField::kind` | `InputKind::Text` | The keyboard to ask for: `Email`, `Url` or `Number`. `Secret` and `Multiline` are ignored (and assert in debug builds); use `secret_field` or `multiline`. A field over a secret buffer asks for a password keyboard whatever this says. |
| `TextField::capitalize` | sentences for `Text`, none for other kinds | The capitals the keyboard offers. A secret field never asks for any. Android applies it to plain text only. |
| `TextField::on_enter` | none | The Enter key shows `a` and calls `f` in a one-line field. A multiline field types a newline instead. |
| `TextField::on_change` | none | Called with a copy of the text after each change of the text (not of the selection alone). No borrow of the buffer is held, so `f` may read or change the buffer; a change calls it again. A secret buffer's copy is wiped after the call. |
| `TextField::enabled` | always enabled | Enabled while the value reads true (a `Signal<bool>` or a `Memo<bool>`). While false the field takes no input on any path: a tap, double tap, long press and its drag, Tab, an accessibility action and a `FocusHandle` leave it alone, and a focus app code writes to it is taken back at once. It gives up the focus when it becomes disabled (the keyboard hides, a composition ends), so no key, IME edit, paste or menu action reaches it; its handles and menu go, and a selection collapses to its end. A screen reader is told it is disabled. Drawn at 38 % opacity (box, text, placeholder, eye and error line, still in their roles). The text and the error stay. Changing the value rebuilds nothing. |
| `TextField::error` | none | A message under the field while `message` gives one (below). The app's text, never the field's: do not put what the user typed in it, and on a secret field give nothing that hints at the secret. |
| `TextField::focus_handle` | none | Binds the handle to the field's box (the element `build` returns), so `handle.focus()` moves the focus there as a tap does: the keyboard starts for it and nothing else opens. On a secret field it focuses the box, never the eye. Refused while the field is disabled, gone, hidden or behind a modal element (`FocusHandle` in the core reference, section 9). |
| `TextField::allow_copy` | `true` | With `false`, the menu offers neither Copy nor Cut, and Ctrl+C, Ctrl+X and the software keyboard's Copy and Cut do nothing, a revealed secret's too: nothing goes to the clipboard. Selecting, pasting and typing still work. The on-screen keyboard can still read a plain field's text (its surrounding and selected text), so a keyboard app can read it; a secret field gives the keyboard bullets only. |
| `TextField::accept` | every character | Takes only the characters `f` accepts, on every path the user's text enters by: typed keys, the keyboard's commits and composing text, and a paste. A refused character never reaches the buffer. `f` runs on the UI thread, one character at a time, by value, with no borrow of the buffer held; keep no copy of what it sees (on a secret field it sees the secret's characters). The app's own writes to the buffer are not filtered. It is the core's `EditFilter::with_accept` (`framebind-core` reference, `EditFilter`). On a `secret_field` the text stays masked and wiped as it is without the option. In a multiline field Enter and a pasted line break reach `f` as `'\n'` (or `'\r'`). A one-line field turns each line break it takes into a space, so `f` is asked about `' '` for it and a line break goes in only when a space would. The option is read when the field is built: a rebuilt field takes the new one. |
| `TextField::max_chars` | no limit | Takes at most `n` characters, counted as grapheme clusters (an emoji family or a letter with its accent is one). An insertion is filtered by `accept` first, then cut to the room left, so a paste fills the field up to `n`; a full field takes nothing more. The app's own writes are not cut. It is the core's `EditFilter::with_max_chars`. In a multiline field a line break is a character, and `"\r\n"` is one. The option is read when the field is built: a rebuilt field takes the new one. There is no counter: show one from a memo, as the gallery's nickname does (`"12 / 20"`). |
| `TextField::autofill` | no hint | Never on a master password or a vault entry. Says what the field holds, so the user's password manager can fill it; without it the system's autofill is told nothing about the field ([`security.md`](../security.md#autofill)). A fill replaces the text through `accept` and `max_chars` and calls `on_change`; it moves no focus, presses no Enter and reveals nothing. The field's fill takes a light tint of the accent until its text changes again. `Password` and `NewPassword` go on a `secret_field` only, which takes no other hint but `OneTimeCode`; a multiline field takes `StreetAddress` only; any other hint is ignored, and a debug build stops when the field is built. A `search_field` has no such option. Android, and the iPhone (built, not checked on a device); on the Mac, Windows and Linux a hint does nothing. |
| `TextField::read_only` | never read-only | Read-only while the closure returns true; it follows the signals it reads, so a view and edit toggle needs no rebuild (a closure and not a flag, because the value changes while the field is shown). The field takes the focus (tap, Tab, accessibility action), selects (double tap, long press and its drag, Select all, the handles, Shift with the arrows) and copies as `allow_copy` and a secret's rules say; a screen reader is told it is read-only and still reads its text and selection. It takes no edit from any path: typing, paste, cut, Backspace, Delete, a keyboard's commit, composition or delete, and Enter in a multiline field change nothing, and `on_change` does not run. `on_enter` still runs. The menu offers Copy and Select all only. No on-screen keyboard is started or shown, and one that was up is hidden when the field turns read-only, a composition ending with its text kept. No caret, no caret handle, no blink timer. Look: an editable field's at rest (not dimmed), the 2 dp `Primary` border while focused, as its only focus indicator (a value to confirm: the design has no read-only row). A `secret_field` takes it too: masked, the eye works, copy only while shown. `enabled(false)` still wins. |

**Look.** A box with a 1 dp `FieldBorder` border (2 dp `Primary` while focused, `FieldBorderHover` under
a mouse pointer, where the cursor is the text cursor, or the default one while the field is disabled), `Radius::m`
corners, `SPACE.l` side padding and top and bottom padding that centres one body line in `Controls::control_height` (at most `SPACE.m`), at least `Controls::control_height` tall (44 dp at `Touch` and 32 dp at `Compact` in the default look), tapped over `Controls::min_target` through a hit outset. Text is
`TypeRole::Body` in `OnSurface`. The caret is 2 dp `Primary`, shown only while focused with
no selection; it blinks 500 ms on, 500 ms off on a timer (no frames in between) and turns
solid on every change. With no caret, as while there is a selection, no timer runs. While
`Env::window_active` is false (an inactive window on the native Mac) the caret is hidden and no
timer runs, and the border is the resting one; so it is while `Env::window_focused` is false, behind a
sheet or a panel. Both are back at once with the keyboard. The selection is `Controls::accent_fill`
(`Primary`) at alpha `0x55` and shows only while the field is focused, in such a window too.

**Error line** (`TextField::error`). While `message` gives a message it is drawn under the box
in `TypeRole::Caption` and `ColorRole::Danger`, `SPACE.xs` below it, from its left edge and
wrapping to its width. The box's border does not change, and the box is still what `build`
returns. The field takes the line's height plus `SPACE.xs` as a bottom margin under the box,
so what follows moves down; with no message the field looks and lays out as one without an
error. A focused field's keyboard reveal reaches the bottom of the line (`BuildCx::bind_reveal_below`),
and the reveal is asked for again when the line appears under a focused field. How it is laid out (`field/error.rs`): the line is an absolutely placed child of the
box, and the message is an in-flow, never-shrunk child of the line; the line's height and the
box's margin are read from the message's laid-out height. The message cannot be the line
itself: the layout engine gives an absolutely placed child with an automatic height, placed
below its parent, a height of 0 (`framebind-layout`, `flex.rs`, `layout_absolute` and
`child_size`). To accessibility services the message is the box's `Semantics::error` (its
description, with the field marked invalid), read with the field and never as a text of its
own; it is announced once, assertively, when it appears (at build too) or changes to another
message, not when it clears or the same message is set again. A touch on the line reaches
what is below it, never the field. Showing, changing and clearing it rebuild nothing. Limits:
inside a parent of fixed height a message that appears overflows it; in a row that centres
its children the field shifts up when its message appears; scrolling a focused field into
view, and the field's accessibility bounds, cover the box only, so the message can sit under
the on-screen keyboard; inside a scroll view the line is culled once the box has scrolled
fully out of view.

**Touch.**

- A tap focuses the field (`Env.focus` becomes the field's box) and puts the caret under the
  finger. A tap on the focused field also asks for the keyboard again (the user may have
  closed it with Back).
- A right click (two fingers on a trackpad) focuses the field and opens its menu at the pointer,
  inside the window. On the selection it keeps it; on other text it selects the word there, and off
  the text it places the caret. That is a Mac's rule, on every platform: Windows and Linux place the
  caret and select nothing.
- The context-menu key (a keyboard's Menu key, Shift+F10, Control-Return on macOS 15) opens the menu
  over the caret or the selection with its first item highlighted, a border in the look's `Focus`
  colour. The field keeps the focus and its selection. The arrows, Home and End move the highlight
  and stop at the ends; Return and Space choose; Escape closes; Tab closes and moves on; typing
  closes and types. A screen reader hears each highlighted item. Escape also closes a menu the
  pointer opened, which leaves every other key to the field.
- A double tap or a long press on text selects a word; a drag after the long press extends the
  selection word by word. Off the text (past a line's end, on an empty line, below the last
  line) it places the caret with its handle instead, and a drag moves it. Both show the menu.
- **A mouse or a trackpad** does the same with no handles and no menu: those belong to a selection
  that a finger or a pen made or last changed (`Env::touch_input`). A hardware key that changes a
  touch selection, a mouse's click and a focus that Tab moves in take them away; a double tap or a
  long press brings them back. A handle being dragged stays, whatever drags it. A soft keyboard and
  a screen reader leave the kind as it was. The menu of a right click and of the context-menu key
  opens for every pointer. GTK's and Chromium's fields work this way.
- A one-line field never wraps. It scrolls sideways under its clip to keep the caret 8 dp
  inside the text area. A line break that arrives (paste, keyboard commit) becomes one space
  per `\r\n`, `\r` or `\n`.
- Inside a `scroll_view`, the caret stays in view above the keyboard.

**The field menu and handles.** These are part of the field, not public items.

| Part | Behaviour |
| --- | --- |
| Caret handle | A round 22 dp `Primary` handle under the caret after a tap, as on Android. Hides 4 s after the last touch or edit. A tap on it shows the menu. Where `Env::caret_handle` is false (an iPhone, a Mac) a plain caret has none; a finger's selection keeps its two handles. A mouse's click shows none anywhere. |
| Selection handles | Two 22 dp teardrops at the ends of a selection that a finger or a pen made or last changed. Dragging one moves its end; the ends swap when one passes the other. Each touch box reaches 11 dp past the teardrop on the left, right and bottom. |
| Menu | A `Surface` row of text buttons with a shadow, 8 dp above the selection (below it and its handles when the window has no room above), or with its corner at the pointer after a right click, kept inside the window. Actions in order: Cut and Copy (with a selection, unless `allow_copy(false)`), Paste (always), Select all (unless all is selected). |
| Hiding | An action, an edit, a tap on the field, a press outside the field and its handles and menu, or losing the focus hides the menu. It also hides while a handle is dragged. |
| Keys | Ctrl shortcuts and the keyboard's own menu run the same Cut, Copy, Paste and Select all. |

Accessibility services do not see the handles; the menu's buttons are buttons named by their
labels.

**Keys.** Tab and the D-pad move the focus into and out of the field. The border, not a focus
ring, shows the focus.

**Accessibility.** The box is the text input, named by the placeholder, which is also its
accessibility hint (TalkBack reads it with or without text). A service's click focuses the
field with the caret at the end, or, on the focused field, asks for the keyboard and leaves the
caret where it is. A disabled field is a disabled node, and refuses every action. A field with
an error message has it as its description, with the invalid state.

**Font scale 2.** The text and the field's minimum line heights grow with the scale.

```rust
// From crates/framebind-gallery/src/fields.rs.
// email_focus and password_focus are FocusHandle::new(), made in the page's scope;
// error is a Signal<Option<&'static str>> that Continue writes.
let email = text_field(s.email)
    .placeholder("Email")
    .kind(InputKind::Email)
    .focus_handle(&email_focus)
    .error(move || error.get().map(str::to_owned))
    .on_enter(EnterAction::Next, move || password_focus.focus());
    // … the page also gives it an `.on_change(..)` for its echo line, left out here.

// The Continue button: enabled while both fields hold text (`filled` is a Memo<bool>).
button(label("Continue")).enabled(s.filled).on_tap(move || {
    if s.email.with(|b| b.text().contains('@')) {
        error.set(None);
        focus.set(None);
    } else {
        error.set(Some(EMAIL_ERROR)); // "Enter an email address"
        email_focus.focus();
    }
})

let note = text_field(s.note).placeholder("Note").multiline(3, Some(8));
```

### Secret fields

`secret_field` is a one-line password field. A `text_field` whose buffer is secret when it is built (`EditBuffer::new_secret`) is one too, whatever its kind; one whose buffer turns secret later is masked from then on, with no eye. Its security rules:

| Rule | What the code does |
| --- | --- |
| Buffer | Give it a buffer made with `EditBuffer::new_secret`, so its bytes are wiped when they are freed or replaced. A plain buffer turns secret (`EditBuffer::make_secret`) when the field first takes the keyboard, when a one-line field collapses a line break in it (at build, before the collapse rewrites the text), and again before an edit when the app writes a new plain value later; the bytes it held while plain are wiped once, at the turn. The field masks and the keyboard gets the secret kind from the start. |
| Mask | One `•` per grapheme until revealed. A masked secret is read to accessibility services as bullets only. |
| Reveal | A trailing eye button, a text button showing "Show" or "Hide" in `Primary` (`TypeRole::Label`), as tall as the box and at least `Controls::min_target` wide (48 dp at `Touch`, 24 dp at `Compact` in the default look), takes the place of the trailing padding. `TextField::reveal_text(show, hide)` sets the two words (for an app in another language); both are set together, so the eye never reads half in English, and a closure follows the signals it reads. The eye is as wide as the wider of its two words needs (4 dp of padding each side, at least `Controls::min_target`), in both states, and the box keeps that room at its end: both words are in the eye and only the current one has a height, so a tap moves neither the eye nor the text, and font scale and bold text widen it with no rebuild. To accessibility services it is a toggle button named "Show password", on while the secret shows. `TextField::reveal_label` names it instead ("Show code" for a one-time code): one name in both states, the toggle tells whether the secret shows, and the visible words ("Show" and "Hide", or the app's `reveal_text`) do not change that name and are not read beside it: set `reveal_label` in the same language as `reveal_text`. The app's text: it never holds the secret. A closure follows the signals it reads. On a field that is not secret it does nothing. |
| In a capture | While `Env::secrets_hidden` is true (an iPhone's screen is recorded, mirrored or shared) a shown secret is masked, the eye is dimmed (`OnSurfaceMuted`) and reveals nothing, and the secret stays masked afterwards. `TextField::reveal_blocked_text(reason)` is the app's reason: a press on the eye shows it under the box, in the error line's place, in `OnSurfaceMuted`, and announces it. Without it the eye is disabled. |
| Keyboard | Told `InputKind::Secret { revealed }` on each change, so it switches layout. No capitals. No suggestions. |
| Re-masking | A shown secret masks again when the focus leaves the field (to anything but its box or eye), when a press lands outside the field, its eye, handles and menu (`Env.press`), and when the app goes to the background (`Env.foreground`). |
| Copy | A masked secret never copies. Where the platform takes no such copy (`Env::secret_copies`: the Mac, and GNOME on Linux) the menu of a revealed one has no Copy either. A revealed one copies as sensitive: Android keeps it out of clipboard previews, and the platform clears it after 60 s. With `allow_copy(false)` it never copies, revealed or not, and the menu offers no Copy. |
| Disabled | `TextField::enabled` with a false value: the secret stays masked (a shown secret masks again as the focus leaves), and the eye is disabled too (no tap, no pressed look, a disabled node). |
| Cut | Never, masked or revealed. The menu does not offer it. Same for a plain field over a secret buffer. |
| Word select | A double tap, long press or right click on a masked secret selects all of it, so the selection does not show where its spaces are. |
| `on_change` | Receives a copy that is wiped after the call. |

```rust
// From crates/framebind-gallery/src/fields.rs.
let password = secret_field(s.password) // s.password = signal(EditBuffer::new_secret(..))
    .placeholder("Password")
    .focus_handle(&password_focus)
    .on_enter(EnterAction::Done, move || focus.set(None));

// The Form states card: a one-time code whose eye reads "Show code" and that never copies.
secret_field(s.code) // s.code = signal(EditBuffer::new_secret())
    .placeholder("Code")
    .reveal_label("Show code")
    .allow_copy(false)
```

## Chips

### `chip`, `Chip`, `chip_row`, `ChipRow` and `MAX_CHIPS`

```rust
pub fn chip(label: impl Into<TextValue>) -> Chip
impl Chip {
    pub fn icon(self, icon: IconData) -> Self
    pub fn selected(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn on_tap(self, f: impl FnMut() + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
}
pub fn chip_row(chips: impl IntoIterator<Item = Chip>) -> ChipRow
impl ChipRow {
    pub fn label(self, label: impl Into<TextValue>) -> Self
}
pub const MAX_CHIPS: usize = 12;
```

A filter chip: a capsule `ChipStyle::height` tall (`Controls::chip`: 32 dp at `Touch`, 24 dp at
`Compact` in the default look) with the label at `ChipStyle::label_size`, `ChipStyle::padding` at
each end, and an optional 16 dp icon before it. A chip is a toggle the app owns: `selected` gives
whether it is on and `on_tap` is where the app writes the new state, so a row that chooses one of
four is four chips reading one index. A chip with no `on_tap` is disabled, and `enabled` is as
`Button::enabled`.

An unchosen chip is drawn on `ChipStyle::fill` (`Surface` in the default look, `Fill` in Glass) with
a `Controls::border_width` line in `Outline` and its label in `OnSurface`; while a press lasts it
takes `FillPressed`. A chosen chip is `ChipOn` with a line of the same colour and an `OnChipOn`
label. A chip that is not usable draws its label in `OnSurfaceFaint`, and a chosen one that is not
usable is drawn at 0.45 opacity. The chip is tapped over `Controls::min_target` through a hit outset
above and below (a 32 dp chip in a 48 dp target); the outset does not reach past a clipping
ancestor, which is why [`chip_row`] pads its own strip. The look's focus ring is drawn around the
chip. Under a mouse pointer an unchosen chip that is usable draws `Hover` over its fill, or, where
it rests on `Fill` (Glass), goes half way to `FillPressed`; a chosen one does not change.

`chip_row` holds at most `MAX_CHIPS` chips, `ChipStyle::gap` apart, in a horizontal scroll view
that fills the width its parent gives it. The strip is as tall as the larger of the target and the
chip plus the focus ring's room, and padded at the sides by that room, so a tap in the chip's
outset and its ring stay inside the view (48 dp tall at `Touch`, 32 dp at `Compact`; a page that
lines the chips up with its content takes that padding off its own). It scrolls sideways when the
chips do not fit.

To accessibility services a chip is a `Role::Button` named by its label with `Semantics::selected`
(and, in a row, `position` and `set_size`); a row is a group named by `ChipRow::label`. The chips of
a row are one Tab stop (a focus group): Tab enters at the chosen chip, or at the first when none is
chosen, and leaves in one step; the arrow keys move between the chips and stop at the ends; Enter
and Space choose. A chip outside a row is its own Tab stop.

```rust
// From crates/framebind-gallery/src/control_states/chip/mod.rs.
chip_row(FILTERS.iter().enumerate().map(|(index, name)| {
    chip(*name)
        .selected(move || choice.get() == index)
        .on_tap(move || choice.set(index))
}))
.label("Filter")
```

## Search field

### `search_field`, `SearchField`

```rust
pub fn search_field(text: Signal<EditBuffer>) -> SearchField
impl SearchField {
    pub fn placeholder(self, s: impl Into<TextValue>) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn clear_label(self, label: impl Into<TextValue>) -> Self
    pub fn on_change(self, f: impl FnMut(&str) + 'static) -> Self
    pub fn on_enter(self, a: EnterAction, f: impl FnMut() + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
    pub fn accept(self, f: impl Fn(char) -> bool + 'static) -> Self
    pub fn max_chars(self, n: usize) -> Self
    pub fn focus_handle(self, handle: &FocusHandle) -> Self
}
```

An inline search field above a list: a [`text_field`](#text_field-secret_field-and-textfield) with
the look's search shape and two slots. In everything else it is the text field: its height and
target, the border that turns 2 dp `Primary` while it has the focus, touch, selection handles and
menu, `on_change`, `on_enter`, `accept`, `max_chars` and `focus_handle`. The text is plain (`InputKind::Text`, no capitals)
and never secret. The placeholder reads "Search" and the name "Search" unless the app sets them.

- **Shape.** `Controls::search` (`SearchStyle`) sets the fill role, whether the field is a capsule
  and its border: the default look draws `Surface` with a `Controls::border_width` line in
  `FieldBorder` and the text field's corner radius; Glass draws a capsule on `Fill` with no line,
  also while focused. A field that is not a search field keeps the text field's own colours.
- **The magnifier** (18 dp, `OnSurfaceFaint`) comes first, 12 dp from the edge and 8 dp before the
  text. Its size is the same at both densities.
- **The clear button** shows while the text is not empty and is not built otherwise: an `x` (18 dp)
  in a circle as wide as the box is tall, the pressed fill while a finger is on it, and a tap area
  that reaches `Controls::min_target` above and below. It empties the buffer and takes no focus,
  so a field that had the focus keeps it and the keyboard stays, and `on_change` sees the empty
  text. The box keeps `Controls::control_height` of room at its end for it. It is disabled with
  the field.
- **Escape** empties the text while the field has the focus and holds text, and is taken then; with
  no focus or no text the key is left to the platform. It works at both densities.
- **Accessibility.** The box is a text input named by `label` ("Search"), which is not the
  placeholder; the placeholder's text is drawn and not a node. The clear button is a button named
  by `clear_label` ("Clear search"), and is a Tab stop while it is shown. The magnifier is hidden.

Under a mouse pointer the border goes to `FieldBorderHover` (where the look's border is `FieldBorder`),
the clear button fills with `Hover`, and the cursor over the box is the text cursor. The Glass Cancel
button is not drawn.

```rust
// From crates/framebind-gallery/src/control_states/search_field/mod.rs.
search_field(buffer)
    .label("Search rows")
    .placeholder("Search 10,000 rows")
```

## Tab bar

### `tab_bar`, `TabBar`, `TabItem` and `MAX_TABS`

```rust
pub fn tab_bar(selected: Signal<usize>) -> TabBar
impl TabBar {
    pub fn tab(self, label: impl Into<TextValue>, tab: impl FnOnce(TabItem) -> TabItem) -> Self
    pub fn on_open(self, f: impl FnMut(usize) + 'static) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn hidden(self, f: impl Fn() -> bool + 'static) -> Self
}
impl TabItem {
    pub fn icon(self, icon: IconData) -> Self
}
pub const MAX_TABS: usize = 5;
```

A bottom bar of at most `MAX_TABS` tabs over `selected`, the index of the chosen one. `tab` calls its
closure once, at the call, with a new `TabItem` and keeps what it returns (`|t| t.icon(icons::HOUSE)`;
`|t| t` for none). A tap, an accessibility click or Enter or Space on a tab writes its index to
`selected`, then calls `on_open`, also for the tab that is already chosen. Each tab reads `selected`
through a memo of its own, so a choice changes the two tabs concerned.

A dialog of the page covers the bar too, so a tab does nothing while one shows. A tab
bar inside the dialog works, and a dialog whose page another page covers holds nothing.

`Controls::tab_bar` (`TabBarStyle`) sets the shape, and the same sizes hold at both densities:

- **Attached** (no side inset: the default look). `Surface` (the look's `Bar` material) with a
  `Controls::separator_width` line in `Separator` on top, `TabBarStyle::height` tall (80 dp), the
  tabs 10 dp from the top. A tab is a 22 dp icon in a 56 x 30 pill with a 12 dp label under it. The
  chosen tab's pill is `AccentTint` (`AccentTintStrong` on any tab while a finger is on it, chosen
  or not) with its icon in `Primary` and its label in `OnSurface`; the others are `OnSurfaceMuted`.
- **Floating** (a side inset: Glass). A capsule on the `Bar` material's fill and border, centred,
  90 dp wide a tab (times `Env::font_scale` when it is above 1), at least the side inset from each
  side and at most 480 dp wide, and the bottom inset above the bottom edge, with the icon and the label
  inside each tab's lozenge; the chosen tab's lozenge is `Fill` (the pill role) with icon and label in
  `Primary`, the others `OnSurface`. Tabs share the width equally.
  The lozenge is opaque: `Fill` as it is on a card (over `Surface`), and `Surface` while a finger is on
  it. Glass under the other tabs is held to a tone their labels can be read on: it is drawn toward its
  tone over black or over white, the one `OnSurface` reads better on (dark in the dark theme and light
  in the light one, with the look's own colours), by the least share that gives `OnSurface` 3.1:1 over
  27 backdrops (each channel at 0, a half and 1), at rest and under `Hover`. So in the Glass look with
  its own colours every label and icon keeps 3:1 over any page, at every material and level, at rest and
  under the pointer. Apple turns such a bar from light to dark by what lies under it; the framework
  reads nothing back from the GPU, so it dims instead. An app's own colours: its `OnSurface` is held to
  the same, but a middle grey may reach 3.1:1 on neither side, and then has a flat bar of the better one
  (2.8:1 or more for an opaque grey); its `Hover`, where `OnSurface` cannot be read on it even on that
  flat bar, and its accent on the lozenge are the app's to check.

The bar keeps `Env::safe_area`'s bottom edge clear: an attached bar grows by it, so its fill reaches
the screen's edge and the tabs sit above it; a floating bar rests above the larger of that edge and
its bottom inset. Put the bar outside a box that pads the safe area itself, or the edge is counted
twice. The bar is as tall as its largest label needs at a large font scale. An attached bar's tab is
at least `TabBarStyle::item_width` wide and as wide as its label needs, so no label is cut; a
floating bar's tabs share the width equally, and each label stays on one line. A look or density
change lays it out and repaints it with no rebuild.

`hidden` collapses the bar while its closure reads true: no room, nothing drawn, no touch, and no
node in the accessibility tree or the Tab order. The bar is built again when it shows, so a tab that
had the focus loses it; the choice is the app's `selected` signal and stays. The app owns the
condition. For a bar that goes while the soft keyboard is up, read `Env::keyboard_inset` (above 0
while it shows), not the safe area's bottom edge, which holds the keyboard and the system bars
together.

To accessibility services the bar is a tab list (`Role::TabList`) named by `label` ("Tabs"), with
the number of tabs as its `set_size`, holding one tab (`Role::Tab`) per tab, each marked selected or
not with its `position`. The tabs are one Tab stop (a focus group): Tab enters at the chosen tab,
the arrow keys move between tabs and stop at the ends, Enter and Space choose. Under a mouse pointer a
tab that is not chosen shows the pill in `Hover`; the chosen one keeps its pill.

```rust
// From crates/framebind-gallery/src/control_states/tab_bar/mod.rs.
tab_bar(selected)
    .tab("Home", |t| t.icon(icons::HOUSE))
    .tab("Pages", |t| t.icon(icons::LAYOUT_GRID))
    .hidden(move || hide.get())
```

## Sidebar

### `sidebar`, `Sidebar`, `SidebarRow`, `SidebarPane`, `sidebar_button` and `sidebar_fits`

```rust
pub fn sidebar(title: impl Into<TextValue>, selected: Signal<usize>, pane: SidebarPane,
               button: impl Into<TextValue>, content: impl View + 'static) -> Sidebar
impl Sidebar {
    pub fn row(self, label: impl Into<TextValue>, row: impl FnOnce(SidebarRow) -> SidebarRow) -> Self
    pub fn on_open(self, f: impl FnMut(usize) + 'static) -> Self
}
impl SidebarRow {
    pub fn icon(self, icon: IconData) -> Self
}
impl SidebarPane {
    pub fn new(cx: &mut BuildCx, wanted: Signal<bool>) -> Self
    pub fn is_shown(self) -> bool
    pub fn toggle(self)
}
pub fn sidebar_button(label: impl Into<TextValue>, pane: SidebarPane) -> IconButton
pub fn sidebar_fits(cx: &mut BuildCx) -> Memo<bool>
pub const MIN_WIDTH_WITH_SIDEBAR_DP: f32 = 640.0;
```

The navigation of a desktop window: a pane of rows under `title` at the leading side, one of them
selected, and `content` in a panel beside it. `selected` is the index of the selected row, and an
index past the last selects none; the app decides what `content` shows for it. `row` calls its
closure once, at the call, with a new `SidebarRow` and keeps what it returns
(`|r| r.icon(icons::HOUSE)`; `|r| r` for none). A tap, an accessibility click or Enter or Space on a
row writes its index to `selected`, then calls `on_open`, also for the row that is already selected.
Each row reads `selected` through a memo of its own, so a choice changes the two rows concerned.

`sidebar_fits(cx)` is true while `Env::density` is `Compact` and `Env::window_size` is at least
`MIN_WIDTH_WITH_SIDEBAR_DP` wide. An app does not need it for the sidebar, which follows the window's
width by itself: build one tree with the sidebar at every width. The window's size is 0 while the
app's root is first built, so that build reads false; the host sets the size before the first frame.

- **A narrow window** (decided 2026-12-17). Under `MIN_WIDTH_WITH_SIDEBAR_DP` the pane is hidden and
  the content takes the whole width. Nothing is built again, so typed text, the focus, the scroll
  position, pushed pages and an open dialog stay. The button or the key then shows the pane over the
  content, which does not move: in its material, with the look's overlay shadow, with the focus on the
  selected row, and with the content out of reach for the keyboard and for accessibility services. A
  row opens its page and closes the pane. A click outside, Back, Escape, the key and the button in
  the pane's header close it, and the focus goes back to where it was. When the window is wide again,
  the pane shows beside the content if the person had it there before.
- **Hiding the pane.** A `SidebarPane` holds whether it shows, and goes to `sidebar` and to the
  `sidebar_button` in its content. One handle is for one sidebar: a debug build refuses a second
  sidebar with it, and a tap on a button whose handle no sidebar has. `wanted` is the app's signal, what the person wants in a window with the room; the
  app may store it, as a narrow window never writes it. `is_shown` is true while the pane shows, beside
  the content or over it, and `toggle` hides or shows it. A hidden pane is not drawn, takes no touch,
  and has no node in the accessibility tree and no place in the Tab order. It stays built, so a toggle
  builds nothing of it and measures none of its text again. The pane comes and goes at once.
- **The button.** `sidebar_button(label, pane)` is an icon button that toggles the pane, read as
  pressed while the pane shows, its icon as tall as a row's and in the `Icon` colour; put it in the bar
  of the page beside the pane. A pane over the content covers it, so the pane's header then has the
  same button, named by `sidebar`'s `button`. The sidebar also binds the key S with Control and Meta
  held, which runs where the platform's host sends that key to the app.
- **Keys.** The rows are one Tab stop (a focus group): Tab enters at the selected row and leaves in one
  step into the content, also when the rows scroll or the selected one is out of view. The arrow keys
  move the focus between the rows and stop at the ends; they open nothing. The rows scroll in a window
  too short for them, and the focused one is kept in view.
- **A dialog of the content** covers the content alone, and holds the person until it is closed: while
  it shows, a row, the button and the key do nothing. A sidebar inside the dialog works, and a dialog
  whose page another page covers holds nothing.
- **Look.** `Controls::sidebar` (`SidebarStyle`) sets the sizes. The pane is the look's `Sidebar`
  material with its title in `OnChromeMuted`, in the caption type. A row's label is in the label type
  and `OnChrome`, with its icon in `SidebarIcon` and as tall as a line of the label, at every font
  scale; the selected row is filled with `SidebarSelected` and its label and icon are
  `OnSidebarSelected`. It keeps that fill under a pointer and a press. Another row shows the style's
  hover fill under a mouse pointer, but not under the keyboard's focus ring, and `FillPressed` while it
  is pressed. A row is at least `SidebarStyle::row_height` and `Controls::min_target` tall, and grows
  with its label at a large font scale.
- **The focus ring** is drawn inside the row, since rows touch. It is the look's ring, in the style's
  `focus_role`, which has to reach 3:1 on the pane (`Focus` in the default look), and in
  `OnSidebarSelected` on the selected row, whose fill may be the colour of the ring.
- **The content panel.** With a `content_inset` (the default look) it is raised: the look's `Card`
  material and card level at the sidebar's `content_radius`, standing on `Chrome`, with no inset at the
  side of a shown pane. With none (Glass) it is flat: `Background` fills the window, behind the pane's
  inset too. The card's line is drawn over the content, which is cut to the panel's box and not to its
  round corners: a content box with a fill of its own has square corners under the line.

To accessibility services the pane is a list named `title` with the number of rows as its `set_size`,
holding one list item per row with its `position`, each marked selected or not. The title and the icons
are not read again. Over the content the pane is a modal group named `title`, and the list in it has no
name, so the title is still read once. The content follows the pane.

Give the sidebar the window's whole height inside the safe area, and paint the box behind it in
`SidebarStyle::ground()`, the role the content panel stands on, so a strip the safe area keeps clear
reads as part of the window: `Chrome` under a raised panel, `Background` under a flat one.

```rust
// From crates/framebind-gallery/src/sidebar_form.rs, with `pane` the state's
// `SidebarPane::new(cx, signal(true))`.
let mut view = sidebar("Gallery", selected, pane, SIDEBAR_BUTTON, content)
    .row("Home", |r| r.icon(icons::HOUSE));
for page in Page::ALL {
    view = view.row(page.title(), move |r| r.icon(page.icon()));
}
```

## Scrolling and lists

### `scroll_view` and `ScrollView`

```rust
pub fn scroll_view<C: Children + 'static>(content: C) -> ScrollView
impl ScrollView {
    pub fn horizontal(self) -> Self
    pub fn offset(self, s: Signal<f32>) -> Self
    pub fn fit(self) -> Self
    pub fn extent(self, dp: f32) -> Self
    pub fn on_phase(self, f: impl FnMut(ScrollPhase) + 'static) -> Self
    pub fn handle(self, handle: ScrollHandle) -> Self
    pub fn scroll_bar(self, bar: ScrollBar) -> Self
    pub fn content_inset(self, inset: Signal<ContentInset>) -> Self
    pub fn under_bars(self) -> Self
    pub fn refresh(self, refresh: Refresh) -> Self
}
```

A vertical scroll view over `content` (stacked top to bottom). The viewport clips the
content. The content is laid out at its full length along the scroll axis (it never shrinks)
and stretched across it. Scrolling is a paint translation: it repaints but never lays out
again.

**Size.** Along its parent's main axis the viewport fills what the parent gives it and asks for
nothing itself (CSS `flex: 1 1 0`), so its siblings keep their size. In a parent without a
definite size (another scroll view's content) that is 0: use `fit` or `extent` there.

| Option | Default | Effect |
| --- | --- | --- |
| `ScrollView::horizontal` | vertical | Scrolls left to right; content side by side. |
| `ScrollView::offset` | internal | Binds the offset (dp from the start; negative or past the end while overscrolled) to `s`, both ways. The view writes it every frame it moves. `s.set(x)` jumps there, clamped to the range, stopping any motion. A non-finite value is refused and the current offset written back. A value set before the first layout is clamped once sizes are known. If `s` is disposed first, the view scrolls on without it. |
| `ScrollView::fit` | fill | Sizes the viewport by its content (`flex: 0 1 auto`). In a parent with a definite size it starts from its full content length and shrinks with its siblings. |
| `ScrollView::extent` | fill | A fixed length of `dp` along the parent's main axis (`flex: 0 0 dp`). Not finite or negative: 0. |
| `ScrollView::on_phase` | none | Calls `f` with the new `ScrollPhase` each time it changes, once per change, after the event or frame that made it, never once per frame; the start, `Idle`, is not told. `f` runs with no borrow of the view held and untracked. See "Phases" below. |
| `ScrollView::handle` | none | Binds a `ScrollHandle`, whose jumps and animated scrolls then move this view, until the view goes or another view binds the handle (the last binding wins). Its row calls do nothing on a scroll view. See "`ScrollHandle`" below. |
| `ScrollView::content_inset` | none | Keeps `inset`'s room at each end of the content (a `ContentInset`: `start` the top, `end` the bottom, along the axis) for bars that float over it. The content is padded by it, so its first row rests `start` dp from the viewport's start and its last `end` dp from its end, and scrolls under the bars to the viewport's edges. The scroll bar's track runs between the insets, and its thumb is as long as the share of the content that shows between them; a caret reveal and an accessibility page keep to the box between them. It follows the signal: a write lays the content out again. |
| `ScrollView::under_bars` | none | Takes the inset of the nearest `bars_inset` around the view, as `content_inset` does with its own; none outside one. |
| `ScrollView::refresh` | none | A pull down at the top refreshes the content. See "`refresh` and `Refresh`" below. A view that scrolls sideways ignores it. |

Limit: an outside write of the very value the view itself wrote since the last flush cannot be
told from the view's own write, and is not a jump.

**Bars over the content.** `ContentInset::new(start, end)` (dp; not finite or negative: 0;
`ContentInset::ZERO`, `start()`, `end()`) is the room a scroll view keeps for bars that float
over its ends, as UIKit's `contentInset`. `bars_inset(inset, make)` gives `inset` to every
`under_bars` scroll view and list built inside `make`'s view, however deep (a `provide` of a
type of the crate's own): the place that floats the bars says once how much room they take.
A `snackbar_host` inside one rests its snackbars above the inset's end. The keys follow the
inset too: the view tells core (`BuildCx::bind_content_inset`), so Tab or Shift+Tab with nothing
focused starts on the first row clear of the top bar (the last clear of the bottom bar) and
scrolls nothing; a key page pages the box between the insets, and the row it brings in comes to
rest just above the bottom bar (just under the top bar, going back). A measured list anchors on
the first row at or below the top inset's edge, so a row under the top bar that changes height
moves none of the rows between the bars.

**Scroll bar.** `ScrollView::scroll_bar(ScrollBar)` (`#[non_exhaustive]`) chooses it:
`ScrollBar::Look`, the default, has the look's bar at `Density::Compact` and none at
`Density::Touch`, where the view builds no element for it; `ScrollBar::Always` has the look's bar
at every density, and one that stays even where the look's fades; `ScrollBar::Never` builds none.
The bar runs along the viewport's end edge (its bottom edge when the view scrolls sideways),
`thickness + 2 × inset` dp across. Its thumb is as long as the share of the content that shows,
never shorter than `min_thumb`, and moves with the offset; a view with nothing to scroll draws
none. A drag of the thumb scrolls the view by as much of the content's range as it moves along the
track's travel; a drag that starts on the track beside it is the view's own and scrolls it as a
drag on the content does, and a wheel over the bar scrolls the view. A click on the track before
or after the thumb pages back or forward, as an accessibility page does. A bar that fades
(`ScrollBarStyle::fades`) shows in full each time the view moves, holds 800 ms after the last
move, then fades out in 5 steps 40 ms apart and asks for no frame between them, only a wake time;
the pointer over it holds it, and leaving starts the hold again, counted from the leave.

A bar that fades lies over the content's edge and takes no room from it. A bar that stays takes
room beside the content: the content leaves `thickness + 2 × inset` dp free at its end edge (12 dp
in the Soft look's `Compact`), and the bar lies there; a look or density switch changes that room,
which is a layout change, and a scroll does not. While the bar shows it takes the pointer over its
own strip, and its hit outset reaches inwards to the look's smallest target
(`Controls::min_target`) where no other element is hit: an outset takes no point from a row's own
box. While it does not show it lets input through. It is hidden from accessibility services, which
scroll the view through its pages, and is no Tab stop. It is a strip, the content's last child,
with a track and a thumb inside it, all three element visuals: scrolling moves them by two paint
transforms, and their sizes follow the look and the view's lengths only, so a scroll, a fading
bar's wake and its fade lay nothing out. A thumb drag's move and its frame, and a wheel step under
a fading bar and its frame, make no heap operation. With `ScrollBar::Look` the view binds its
children to the density: a switch to `Compact` builds the bar after the content's rows, which stay
as they are, and one to `Touch` drops it with its fade.

**Motion.**

| Behaviour | Value |
| --- | --- |
| Overscroll | Rubber-band resistance past an edge, starting at 0.55 of the finger's motion, at most 25% of the viewport. |
| Fling | On Android, the platform's own scroller (`android.widget.OverScroller`, run by the host and reported every frame; `FlingCurve::Host`), along the view's axis. Under `FlingCurve::Decay` (the Apple host's default), UIKit's deceleration in the framework: the speed times 0.998 every millisecond, about 0.4995 times the release speed in distance, over when the speed is under 0.5 dp/s; a touch release and a trackpad release use it alike, and a bounce's throw-back too, at most at the config's maximum speed. Elsewhere, and in tests, stock Android's `OverScroller` spline in the framework (`FlingCurve::Spline`, the default). The limits come from the host through `Env::fling`: on Android the platform's minimum and maximum fling velocity; by default release speed capped at 8000 dp/s, slower than 20 dp/s does not fling. A ninth host fling at once runs the spline. |
| Bounce | A fling that reaches an edge hands its velocity to a `SpringConfig::SNAPPY` spring that overshoots (at most 25% of the viewport) and returns. A fling the host runs is stopped there, its speed at the edge placed between two reports. The spring ends, and the content snaps to the edge, once it is under half a physical pixel from it and moves under half a pixel in one frame at its speed (the frame is the display's, the density is `Env::scale`). |
| Touch during a fling | Stops it at once and holds the content where it stopped, as a drag with no movement; it does not tap the row under it. Lifted without a drag, or taken by another view's pan, the hold ends as a release at rest; dragged, the drag goes on from the hold. A touch during a bounce holds the content past the edge the same way (the overscroll it caught follows the finger 1:1 back towards the edge), and the release springs back; a touch during an animated scroll stops it as it stops a fling. |
| Wheel step | A `ScrollInputPhase::Step` moves the content by its delta at once, clamped to the range: no rubber band, no fling, and the motion a step moves the content out of stops. A positive delta moves the content down (a drag's sign). A view with nothing to scroll, and a step at the edge it points at, are not taken, so the view around gets them; a step refused at the edge leaves a running motion as it is. |
| Trackpad scroll | A `Begin` stops a fling or grabs a bounce. The view takes it when it can move the way its first move goes (`AxisScroll::Begin`'s `delta_dp`), so a view at its edge passes the scroll to the view around it; a begin no view took that way is offered once more, with no direction, to the views along the axis, outermost first and moving inwards, and the first with content to scroll takes it, so a list with nothing around it that can scroll stretches at its edge. Each `Update` moves the content by its delta with the drag's rubber band past an edge, and the `End` flings with its velocity on `Env::fling`'s curve or springs back from past an edge. A scroll that ends with no velocity does not fling. The deltas are not divided by a zoom the view is drawn at, as a pan's are. |
| Heap | An `Update` or a `Step` makes no heap operation in the dev profile: the offset signal and the offset the view shows are each written in place, and the effect and bindings each write wakes (the jump effect, the transform and the scroll position) rerun off the heap. A touch move of the same list makes the same, and its frame makes none. |
| Press highlight | Rows inside show their press highlight late, so scrolling does not flash them. |
| Resize | The offset is clamped to the new range; under a dragging finger the content stays in view. |
| Caret reveal | When a focused field asks, and the caret plus 16 dp does not show, it stops any fling and jumps just far enough. A request during a drag waits for the finger to lift. |

**Keys.** Tab and the arrows along its axis page it when the focus would leave it while there
is more content that way, then focus what came into view. With no control inside, it takes the
focus itself (the look's focus ring, with its gap in `Background`).

**Phases.** `ScrollPhase` (`#[non_exhaustive]`) says what moves the content: `Idle`,
`Dragging` (a finger or a trackpad scroll), `Flinging` (the framework's spline or decay, or a
fling the host runs), `Bouncing` (the spring back from an edge) and `Animating` (an animated
scroll, `ScrollHandle::animate_to`). Its changes are the scroll's events: a drag's start and
end, a fling's end, a bounce's end and an animated scroll's end. A pan's claim or a trackpad scroll's
begin is `Dragging`; the release is `Flinging`, `Bouncing` (released past an edge) or `Idle`.
A touch that stops a fling, a bounce or an animated scroll is `Dragging` when it goes down, as
on a Compose list: the finger holds the content, and the phase stays `Dragging` through its
pan's claim to the release. Lifted without a drag it is `Idle` at the lift (`Bouncing`, then
`Idle`, when it held the content past an edge), and a pan of another view that takes the touch
ends the hold the same way at its claim. A touch at rest tells nothing until its pan claims. A
trackpad scroll's begin on a fling is `Dragging` too. An animated scroll is `Animating`, then
`Idle` when it lands. A wheel step tells nothing at rest, and `Idle` when it stops a motion, as a jump, a page
or a reveal does. Overscroll is not a phase: the offset is
negative or past the end while it lasts. A listener adds no heap operation to a frame that
changes no phase. At most 8 phases (`MAX_PHASE_TELLS`) are told per event or frame: a
listener that changes the phase each time it is called hears the rest at the next one, and the
app gets one `ScrollPhaseLoop` warning (`App::take_warnings`). It is not the scroll input's phase, `framebind_core::ScrollInputPhase`.

**Accessibility.** A scroll view that reports its position and pages: a page jumps one
viewport less 48 dp (at most half a viewport kept, in a short one), clamped, and stops any
motion.

```rust
// From crates/framebind-gallery/src/widgets.rs.
scroll_view((column((icons_card(), progress_card())).gap(SPACE.m).padding(SPACE.l),))
```

### `virtual_list` and `VirtualList`

```rust
pub fn virtual_list<V: View + 'static>(
    len: impl Fn() -> usize + 'static,
    row_height: f32,
    row: impl Fn(usize) -> V + 'static,
) -> VirtualList
impl VirtualList {
    pub fn measured(self) -> Self
    pub fn sticky_rows(self, is_header: impl Fn(usize) -> bool + 'static) -> Self
    pub fn key<K: Eq + Hash + Clone + 'static>(self, f: impl Fn(usize) -> K + 'static) -> Self
    pub fn offset(self, s: Signal<f32>) -> Self
    pub fn extent(self, dp: f32) -> Self
    pub fn on_phase(self, f: impl FnMut(ScrollPhase) + 'static) -> Self
    pub fn handle(self, handle: ScrollHandle) -> Self
    pub fn scroll_bar(self, bar: ScrollBar) -> Self
    pub fn refresh(self, refresh: Refresh) -> Self
}
```

A vertical list of `len()` rows, each `row_height` dp tall (or, with `VirtualList::measured`, as
tall as its content), inside a scroll view (it drags,
flings and bounces the same way). It builds only the rows in the viewport plus 4 more on each
side. `row(index)` builds one row, in its own scope, when it comes near; the scope is disposed
when the row goes out of range. A row that stays in range keeps its state.

| Option | Default | Effect |
| --- | --- | --- |
| `VirtualList::measured` | fixed rows | Makes each row as tall as its content, with `row_height` as the estimate for rows not measured. See "Measured rows" below. |
| `VirtualList::key` | keyed by index | Keys rows by `f(index)` (an item id), so a row's scope moves with its item on insert or remove. `f` is tracked. Keys must be unique: of rows with equal keys only the first is built. `row(index)` is called once, with the index at build time; keep the item's id, not the index. |
| `VirtualList::offset` | internal | Binds the scroll offset both ways, as `ScrollView::offset`. `s.set(i as f32 * row_height)` brings row `i` to the top. In a measured list the offset is a position in the content, not `index × row_height`: use `handle` for a row. |
| `VirtualList::extent` | fill | A fixed length along the parent's main axis, for a list in a parent without a definite size. |
| `VirtualList::on_phase` | none | Calls `f` with the new `ScrollPhase` each time it changes, as `ScrollView::on_phase`. |
| `VirtualList::handle` | none | Binds a `ScrollHandle`, as `ScrollView::handle`; its row calls bring row `index` (the last row when `index` is past the end, counted after the `MAX_DP` cut) to the top at `index × row_height` (in a measured list at the sum of the heights above it), as near as the range allows. A list with no rows takes no row call. |
| `VirtualList::content_inset`, `VirtualList::under_bars` | none | As `ScrollView::content_inset` and `ScrollView::under_bars`. The rows under the bars are built, and a row call brings a row to rest just under the top inset. |
| `VirtualList::sticky_rows` | none | Names the header rows: `is_header(index)`, tracked. The header of the section at the top stays there. See "Sticky rows" below. |
| `VirtualList::refresh` | none | As `ScrollView::refresh`. A list with no rows can be pulled too. |

Rules and limits:

- Without `measured`, each row sits in a box `row_height` tall and as wide as the list, at
  `index × row_height`; taller content overflows into the next row.
- A `row_height` below 1 dp, or not finite, is taken as 1 dp.
- `len` is tracked: when it changes, the content height follows, rows past the end go, and the
  offset is clamped. `len() == 0` is an empty list.
- `row` is called untracked: what it reads does not rebuild rows. A row whose data changes
  reads it inside its own bindings.
- Keyed by index, rows below an insert or remove keep their scopes and the item they were built
  for; such rows must read their data by index. Lists whose items move should use `key`.
- The content is at most `MAX_DP` dp tall (see `docs/reference/framebind-layout.md`). Rows past
  `MAX_DP / row_height` are cut. The list reports this once as a `ListRowsCut` warning with the
  count of rows cut (`App::take_warnings`), and asserts in debug builds.
- There is no `fit` on purpose: a list as long as its content would build every row.
- **Measured rows** (`VirtualList::measured`): a row is measured once it was built and laid out,
  again whenever its size changes, and keeps its height when it goes out of range. A row under
  1 dp counts as 1 dp.
  - The rows on screen stay where they are when a row above them takes a new height: the offset
    moves by the change, and a drag, a fling, a bounce or an animated scroll goes on. A row in
    view that changes moves the rows below it only. At the top of the list nothing shifts. When
    the content gets shorter than the position, the list goes to its end.
  - A scroll back into rows never built (an accessibility page, a fast fling) keeps the row that
    was at the top in its place while the rows it brings in are measured. A page back near the
    start can end a little after it; the next one is at the start.
  - With `VirtualList::key`, the item at the top of the viewport stays there when items above it
    come, go or move, as long as it moves by at most 1,000 rows. When it goes itself, the next
    item in view takes its place. At the top of the list an item put in above shows. Keyed by index, the list stays at its offset.
  - `ScrollHandle::jump_to_row` and `animate_to_row` go to the row's measured top: rows measured
    on the way or after the jump move the target, and the row stays at the top.
  - The list holds at most 1,048,576 rows, and those that fit `MAX_DP` at the estimate; the rest
    are cut as above. The content is at most `MAX_DP` tall: rows measured taller than the estimate
    can push the last ones past it, out of reach, with no warning.
  - After the width or the font scale changes, and after items move, a row out of range keeps the
    height its index had until it is built again. The scroll position and its range count those
    heights, and the estimate for the rows never built.
- **Sticky rows** (`VirtualList::sticky_rows`), in lists of fixed and of measured rows: while the
  rows after a header scroll, the header stays at the top, just under a content inset, and the
  next header pushes it up. At the start of the list, and above the first header, nothing stays.
  - What stays is a copy: the header's row built a second time once the row has gone past the top.
    Keep a header's state outside its row, and give the row a fill, or the rows show through.
  - The copy takes the header's taps. Accessibility services and the keys reach the header once:
    its own row while part of that shows, else the copy, which comes before the rows. Going back
    with the keys, the rows above the view come before the copy.
  - A `FocusHandle` or a `ScrollHandle` bound inside a header names the copy while there is one,
    and the header's own row again after it.
  - It lies over the rows and under the scroll bar, the refresh indicator, a dialog, a snackbar
    and a pushed page. A focused row and a page stay clear of it.
  - `jump_to_row(i)` and `animate_to_row(i)` bring row `i` to rest right below the header of its
    section, and a header to the top, in fixed and in measured lists. Compose differs:
    `LazyListState.scrollToItem` "brings the item at index to the top of the viewport"
    (`LazyListState.kt`, Compose Foundation 1.11.4), and a `stickyHeader` is placed after that,
    over the items (`LazyLayoutStickyItems.kt`), so the header covers the item unless the app
    passes a negative `scrollOffset`. For `UITableView.scrollToRow(at:at:animated:)` with `.top`
    Apple's reference says only that it is "a relative position in the table view (top, middle,
    bottom)", and nothing about section headers; this was not tried on a device.
  - `is_header` is asked for every row when what it reads, or the count of rows, changes. The list
    keeps 4 bytes for each header.
- **Accessibility:** a list of `len()` items (built or not) that pages and reports its scroll
  position; each built row is a list item with its index. A page forward builds the rows it
  brings in.

```rust
// From crates/framebind-gallery/src/list.rs.
let list = virtual_list(
    move || items.with(Vec::len),
    ROW_HEIGHT,
    move |i| list_row(items.with(|v| v.get(i).cloned()), s),
)
.key(move |i| items.with(|v| v.get(i).map(|item| item.id)))
.offset(s.offset);
column((top_bar(g, "List"), header(s), list)).grow(1.0)
```

### `virtual_grid`, `VirtualGrid` and `GridColumns`

```rust
pub fn virtual_grid<V: View + 'static>(
    len: impl Fn() -> usize + 'static,
    columns: GridColumns,
    cell_height: f32,
    cell: impl Fn(usize) -> V + 'static,
) -> VirtualGrid
#[non_exhaustive]
pub enum GridColumns {
    Fixed(u16),
    Adaptive { min_dp: f32 },
}
impl VirtualGrid {
    pub fn square(self) -> Self
    pub fn gap(self, dp: f32) -> Self
    pub fn key<K: Eq + Hash + Clone + 'static>(self, f: impl Fn(usize) -> K + 'static) -> Self
    pub fn offset(self, s: Signal<f32>) -> Self
    pub fn extent(self, dp: f32) -> Self
    pub fn on_phase(self, f: impl FnMut(ScrollPhase) + 'static) -> Self
    pub fn handle(self, handle: ScrollHandle) -> Self
    pub fn scroll_bar(self, bar: ScrollBar) -> Self
    pub fn content_inset(self, inset: Signal<ContentInset>) -> Self
    pub fn under_bars(self) -> Self
    pub fn refresh(self, refresh: Refresh) -> Self
}
pub const MAX_GRID_COLUMNS: u16 = 12;
```

A vertical grid of `len()` cells, filled row by row, for thousands of tiles. It builds whole
rows: the ones in the viewport and 4 more on each side, each cell in its own scope. It scrolls,
flings, takes the wheel and the keys, and is sized in its parent as a `virtual_list` is.

| Option | Default | Effect |
| --- | --- | --- |
| `GridColumns::Fixed(n)` | | `n` columns at every width, 1 to `MAX_GRID_COLUMNS` (0 is 1, more are 12). |
| `GridColumns::Adaptive { min_dp }` | | As many columns as fit with each cell at least `min_dp` wide, at least one. A `min_dp` under 16, or not finite, is 16. |
| `VirtualGrid::square` | `cell_height` | A cell is as tall as it is wide, and `cell_height` is not used. A cell narrower than 16 dp is 16 dp tall. |
| `VirtualGrid::gap` | 0 | Space between the columns and between the rows, in dp; none around the grid. |
| `VirtualGrid::key` | keyed by index | Keys cells by item, as `VirtualList::key`: a cell whose item moves is placed at its new column and row, not built again. |
| `VirtualGrid::handle` | none | Binds a `ScrollHandle`. The index of `jump_to_row` and `animate_to_row` is a cell's: the row that holds it comes to the top. |
| `offset`, `extent`, `on_phase`, `scroll_bar`, `content_inset`, `under_bars`, `refresh` | | As on `VirtualList`. |

Rules and limits:

- **A new width** places the built cells again and builds none of them again. The cell at the
  top of the viewport stays there, as far into its row as it was and so far as the content's end
  allows, whatever number of columns the new width has; after a row call it is the cell the call
  named. It stays the one kept until the grid scrolls, so a window dragged wider and back shows
  what it did. At the start of the grid nothing shifts. A drag, a fling or an animated scroll
  goes on.
- Keep a place for later as a cell's index, not as an offset: an offset shows other cells at
  another width.
- A `cell_height` below 1 dp, or not finite, is 1 dp. Taller content overflows into the row below.
- The content is at most `MAX_DP` dp tall. Cells in rows past that are cut, with one
  `GridCellsCut` warning; a wider window can bring them back.
- When items are inserted above the viewport the grid stays at its offset, as a list of fixed
  rows does.
- **Keyboard:** Down and Up go to the cell below and above in the same column. Left and Right go
  to the cell before and after, on from a row's end to the next row. When the row below is a last
  one that is not full and has no cell in the column, Down goes to the last cell. Down in the last
  row, Up in the first, Left at the first cell and Right at the last leave the grid. Cells with
  nothing to focus are passed over: the key scrolls on past those that show, about 8 views of rows
  at most, and leaves the grid when it finds none, with the grid back where it was. A cell out of
  view is scrolled in, built first if it has to be. Tab goes through the cells in their order. A slider, a text field or a focus group in a
  cell keeps the arrows it uses.
- **Accessibility:** a list of `len()` items (built or not) that pages and reports its scroll
  position; each built cell is a list item with its index. There is no grid role.

```rust
// Square tiles at least 96 dp wide, 2 dp apart.
virtual_grid(|| 10_000, GridColumns::Adaptive { min_dp: 96.0 }, 0.0, |i| text(format!("Photo {i}")))
    .square()
    .gap(2.0)
```

The gallery's Grid screen (`crates/framebind-gallery/src/lists/grid.rs`) shows 10,000 square tiles
in three columns.

### `grid` and `Grid`

```rust
pub fn grid<C: Children + 'static>(columns: u16, children: C) -> Grid
impl Grid {
    pub fn gap(self, dp: f32) -> Self
}
```

A few children in rows of `columns` equal columns (1 to `MAX_GRID_COLUMNS`), inside a page. It
does not scroll and builds every child. It is as wide as its parent. Each row is as tall as its
tallest child, a child that grows fills its row's height, and a last row that is not full keeps
the columns' width. To accessibility services it is a plain group: the children keep their roles.

```rust
grid(2, (card((text("Notes"),)), card((text("Links"),)))).gap(SPACE.s)
```

### `ScrollHandle`

```rust
pub struct ScrollHandle
impl ScrollHandle {
    pub fn new() -> Self
    pub fn jump_to(&self, dp: f32)
    pub fn animate_to(&self, dp: f32)
    pub fn jump_to_row(&self, index: usize)
    pub fn animate_to_row(&self, index: usize)
}
```

A handle an app keeps to move a scroll view or a list from its own code: a "back to top"
button, a jump to a search result. `Copy`; made in the current scope like a signal, and gone
with it. Bind it with `ScrollView::handle`, `VirtualList::handle` or `VirtualGrid::handle`. A call on a handle bound to
nothing (never bound, its view gone, or its scope gone) does nothing; bound twice, it moves the
view bound last. Each call runs at once: the offset signal reads the new offset after it, and
the phase listener hears what it changed (a call from inside the listener is told after the
listener returns). Calls read nothing tracked.

| Call | Effect |
| --- | --- |
| `jump_to(dp)` | Jumps as a write of the offset signal does: clamped to the range, stopping any motion; a jump at rest tells no phase. Not finite: refused. |
| `animate_to(dp)` | Springs the content to `dp`, clamped to the range, with Compose's `animateScrollTo` default (`spring()`: critically damped, stiffness 1,500), and tells `Animating`, then `Idle` when it lands, by the bounce's half-pixel rest rule. A target more than `MAX_ANIMATED_VIEWPORTS` (3) viewports away is jumped to three viewports short of it first, so a scroll to row 9,000 builds a few screens of rows. It replaces any motion: a drag ends (the finger's next moves move nothing, as after a jump), a fling or a bounce stops, a host fling is told to stop, and an animated scroll on its way starts again from rest towards the new target, as Compose's does (a spring that starts still never passes its target, so the content stays between where it was and the target; rows removed under it move the target into the new range and start it from rest too). With `Env::reduce_motion` it jumps; before the first layout it jumps; to where the content rests it does nothing. Not finite: refused. |
| `jump_to_row(index)`, `animate_to_row(index)` | On a list, `jump_to` or `animate_to` the top of row `index` (see `VirtualList::handle`). A measured list keeps the row there while rows are measured, until something else scrolls it. On a `virtual_grid`, `index` is a cell's and its row comes to the top. On a plain scroll view, and on a list with no rows, nothing. |

A touch, a wheel step, an accessibility page, a caret reveal and a jump stop an animated
scroll where it is, as they stop a fling. A frame of an animated scroll that builds no row makes
no heap operation in the dev profile, as a fling frame (the offset signal and the offset shown are written in place),
and an animated scroll ends at rest with no frame asked for. Its `Debug` shows no state.

```rust
let top = ScrollHandle::new();
column((
    button("Back to top").on_tap(move || top.animate_to(0.0)),
    virtual_list(|| 10_000, 48.0, |i| text(format!("Row {i}"))).handle(top),
))
```

### `refresh` and `Refresh`

```rust
pub fn refresh(on_refresh: impl FnMut() + 'static) -> Refresh
impl Refresh {
    pub fn refreshing(self, f: impl Fn() -> bool + 'static) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
}
```

Pull to refresh for `ScrollView::refresh`, `VirtualList::refresh` and `VirtualGrid::refresh`, in Material 3's form: the
content stays still at the top while an indicator comes down over it.

| Option | Default | Effect |
| --- | --- | --- |
| `Refresh::refreshing` | never | Whether a refresh runs, following what `f` reads. The app sets it and ends it; the indicator turns while it is true, whether a pull or the app started the refresh. Without it the indicator goes as soon as the finger lifts. |
| `Refresh::label` | "Refresh" | What accessibility services call the action and the indicator that turns. While it reads empty there is no action. |

- **The pull.** A drag down with the content at its top, by a finger or by a trackpad scroll (one
  with a begin and an end), moves the indicator by half the finger's move up to 80 dp, then by less
  and less, 160 dp at most. A drag back up takes the pull back first, then scrolls the content. A
  release at 80 dp or more (160 dp of the finger) calls `on_refresh` once; while a refresh runs a
  pull does nothing, as in Material 3. A release that still moves down
  does not fling; one that moves up flings the content.
- **What refreshes nothing.** A fling that reaches the top (it bounces), a mouse wheel's steps, a
  release short of 80 dp, and a drag that something else ends (a cancel, a jump, an accessibility
  page).
- **`on_refresh`** runs in the flush of the event, untracked. What it creates (a signal, an `after`
  timer) lives until its next call or until the view goes.
- **Phases.** The pull is `Dragging` and its release `Idle`: the content does not move, and a touch
  while the indicator goes back is a touch at rest.
- **The indicator** is a 40 dp circle with the look's sheet material and raised level, at the middle
  of the view under the top content inset, which cuts it off. An arrow in `OnSurfaceMuted` closes
  into a ring as the pull grows and turns `Primary` once a release refreshes; while the refresh
  runs it rests with its lower edge 80 dp down and holds a 16 dp `spinner`. A critically damped
  spring (stiffness 1,500) brings it to its place or away; with `Env::reduce_motion` it is there at
  once. It paints over the rows and under a dialog, a snackbar and a pushed page, and lets every
  touch through.
- **Cost.** A view without a refresh has none. With one, a view at rest holds one empty element more
  and asks for no frame; the indicator's elements are built when it shows and dropped when it goes.
  A pull's frame makes no heap operation, and a refresh that runs draws the spinner's 8 frames a
  second.
- **Accessibility.** The view has an action named by the label that calls `on_refresh`; it leaves the
  tree while a refresh runs, and the spinner is a progress indicator with the same name. No key
  refreshes, which is a recorded exception to the component contract's rule 3: give a screen that
  expects a keyboard a refresh button.

```rust
let loading = signal(false);
virtual_list(move || items.with(Vec::len), 56.0, move |i| row_view(i)).refresh(
    refresh(move || {
        loading.set(true);
        load_again(); // ends with loading.set(false)
    })
    .refreshing(move || loading.get()),
)
```

The gallery's Pull to refresh screen is `crates/framebind-gallery/src/lists/refresh.rs`.

The gallery's Mixed heights screen (`crates/framebind-gallery/src/lists/mixed.rs`) binds one handle to a
measured, keyed list of 10,000 notes: "Jump to 5,000" calls `jump_to_row` and "Back to top" calls
`animate_to(0.0)`.

### `swipe_row`, `SwipeRow` and `SwipeEdge`

```rust
pub fn swipe_row<V: View + 'static>(content: V) -> SwipeRow
impl SwipeRow {
    pub fn on_swipe(self, edge: SwipeEdge, f: impl FnMut() + 'static) -> Self
    pub fn button_label(self, edge: SwipeEdge, label: impl Into<TextValue>) -> Self
    pub fn background(self, edge: SwipeEdge, role: ColorRole) -> Self
}
#[non_exhaustive]
pub enum SwipeEdge { Start, End }
```

A row whose `content` slides sideways under a horizontal drag, and commits an action when
swiped far or fast enough. The slide is a paint translation; it never lays out.

| `SwipeEdge` | Meaning |
| --- | --- |
| `Start` | Towards the start of the line: to the left (the framework lays out left to right only). |
| `End` | Towards the end of the line: to the right. |

`SwipeEdge` is `#[non_exhaustive]`: a `match` on it outside `framebind-widgets` needs a wildcard arm.

| Option | Default | Effect |
| --- | --- | --- |
| `SwipeRow::on_swipe` | none | Runs `f` when the row is swiped towards `edge` and released past the threshold. One handler per edge; a later call replaces the earlier one. |
| `SwipeRow::button_label` | "Swipe start" / "Swipe end" | Names the button that offers the edge's action to accessibility services, following what `label` reads. Names nothing while the edge has no handler. |
| `SwipeRow::background` | none | Shows `role`'s colour where the content uncovers the row while it is off its place towards `edge` (a delete action's Danger red). Painted only while the content is off its place, over the strip between the row's edge and the moved content, and 1 px under the content's edge so no seam shows at a fractional position; nothing at rest. Shown towards an edge without a handler too, as far as the content follows there. One background per edge; a later call replaces the earlier one. |

Behaviour:

| Situation | Result |
| --- | --- |
| Drag towards an edge with a handler | Content follows 1:1, at most the row's width. |
| Drag towards an edge without one | Rubber-band resistance, at most 15% of the width. A row with no handlers only resists. |
| Release past 40% of the width | Commits, unless the finger was flinging back faster than 1000 dp/s. |
| Release faster than 1000 dp/s towards the edge, after more than 8 dp | Commits. |
| Commit | Slides out with a `SpringConfig::SNAPPY` spring; within half a physical pixel of the edge (the density is `Env::scale`) the handler runs once. If the row is still there at the next frame (its item was kept), the content springs back in. |
| Otherwise | Springs back. The spring ends, and the content snaps to its place, by the same half-pixel rule as the scroll view's bounce. |
| Inside a vertical scroll view or list | A drag that starts mostly horizontal swipes; mostly vertical scrolls (decided in the first 8 dp). A tap still taps the content. |
| During a slide out | New drags are ignored and taps swallowed. If the row is removed meanwhile, the handler does not run. |

The row clips its content to its own box while the content is off its place. It is laid out
as its content is and takes the width its parent gives it. With a background, the row comes in a
box laid out the same way, holding a canvas under the row (hidden from accessibility services);
that box is what the view builds. The background assumes the content fills the row's box, as a
list row does.

**Accessibility and keys.** Each edge with a handler is an action button on the row, named by
its label; activating it runs the handler at once, with no slide. The context-menu key, with
the focus on the content, opens a sheet over the row's end with the same actions as `Plain`
buttons in a `Surface` box with a shadow; Back or a focus or press elsewhere closes it.

```rust
// From crates/framebind-gallery/src/list.rs: in a list keyed by item id, the handler removes the item.
swipe_row(row_content(item, s))
    .on_swipe(SwipeEdge::End, move || items.update(|v| v.retain(|it| it.id != id)))
    .button_label(SwipeEdge::End, "Delete")
    .background(SwipeEdge::Start, ColorRole::Danger)
    .background(SwipeEdge::End, ColorRole::Danger)
```

## Navigation

### `navigator` and `Navigator`

```rust
pub fn navigator<V: View + 'static>(root: impl FnOnce(Navigator) -> V + 'static) -> (Navigator, impl View)
impl Navigator {
    pub fn push<V: View + 'static>(&self, screen: impl FnOnce() -> V + 'static)
    pub fn pop(&self) -> bool
    pub fn depth(&self) -> usize
    pub fn can_pop(&self) -> Signal<bool>
}
```

A screen stack with animated pushes and pops and Android predictive back. `navigator` returns
a handle and the view to place. `root` builds the root screen and receives that same handle, so
the root screen can push. `root` is an `FnOnce`, so it may move what it captured; it runs once and is not called again, even if that build panicked (the root screen then stays empty). What it captured is dropped when it returns: a value that must live with the navigator goes in the view it returns or its scope. Call `navigator` inside the runtime (a root builder or a view); the handle
belongs to the current scope.

`Navigator` is `Copy` and dies with the scope that made it. On a dead handle the methods do
nothing (`pop` returns false, `depth` 0). Use it inside the runtime (handlers, effects,
`App::update`), like a signal.

| Method | What it does |
| --- | --- |
| `Navigator::push` | `screen` runs once, in the next flush, in the screen's own scope, and returns any view: a `Box<dyn View>` is one, and so is a concrete page (a closure that returns `Box::new(page)` of a concrete type does not compile: drop the `Box::new`, or give the closure the return type `Box<dyn View>`). The screen slides in from the end edge with a `SpringConfig::SNAPPY` spring while the one below shifts 25% of the width towards the start and is darkened (its page's `Visual::darken` is 0.3 times the cover at most, so its colours are multiplied by `1 - darken` as they are drawn; no black layer is drawn over it). It takes input after 150 ms of frames, so the second tap of a double tap does not land on it. A screen still sliding out goes at once. The focus is cleared (the keyboard hides). |
| `Navigator::pop` | The top screen slides out towards the end edge and its scope is disposed once it is out. It ignores input from then on. Returns false on the root screen, which is never popped. |
| `Navigator::depth` | Screens on the stack, the root included; one sliding out no longer counts. |
| `Navigator::can_pop` | A signal, true while `depth` is above 1. |

Layout and behaviour:

- The navigator fills what its parent gives it and asks for nothing (`flex: 1 1 0`), and clips
  its screens. Each screen gets an opaque page in `Background`, as large as the navigator;
  give a screen's root `grow(1.0)` to fill the height.
- A transition (a push, a pop, the return of a cancelled predictive back) ends, and the
  navigator stops asking for frames, once the screen is under half a physical pixel from its
  end and moves under half a pixel in one frame at its speed; the screen then snaps exactly to
  its end. At 2.75 px per dp on a 393 dp wide screen at 120 Hz a push draws 47 frames.
  A popped screen is gone earlier, at 0.5 dp from the end edge. The 150 ms input block of a
  pushed screen is unchanged.
- Only the top screen takes input. Covered screens stay built (their state survives) but are
  moved outside the clip once a screen at rest covers them, so they are neither painted nor
  hit; layout still runs for them.
- Accessibility services see only the top screen.
- It registers the app's Back handler, enabled while `can_pop` is true. Predictive back
  `Started` begins on the top screen; `Progress` moves it towards the end edge by up to 8% of
  the width (for a swipe from the left; towards the start from the right) with the screen below
  showing dimmed; `Cancelled` springs it back; `Invoked` pops from where it is.
- A push or pop during a gesture ends the gesture for the navigator: its remaining events are
  swallowed until the next `Started`.
- While `Env::reduce_motion` is true (read untracked when a push, a pop or a predictive back
  starts), the navigator does not slide: a pushed screen fades in over 150 ms over the screen
  below, which stays in place and is not dimmed; a popped screen fades out over 150 ms in
  place. The fade is the page's `Visual::opacity`, so where the page's elements overlap they
  show through each other while it runs (no offscreen layer). A transition keeps the motion it
  started with if the setting changes meanwhile; the next one takes the new value. A predictive
  back still follows the finger; its `Cancelled` returns the screen in a straight line of at
  most 150 ms and its `Invoked` fades it out where the finger left it.
- A gesture the host never ends is dropped at the next touch or when the app goes to the
  background. A held gesture with no event for 5 s springs back.
- On the root screen every back event goes to the platform.

Limit: the 90% scale-down of predictive back is not drawn: the navigator binds no scale
(`Transform::scale` exists). The top screen only shifts.

```rust
// From crates/framebind-gallery/src/lib.rs (simplified).
let (nav, screens) = navigator(|nav| home_screen(nav));
// Later, in a tap handler:
nav.push(list_screen);
```

## Screen structure

### `scaffold` and `Scaffold`

```rust
pub fn scaffold<C: Children + 'static>(body: C) -> Scaffold
impl Scaffold {
    pub fn top_bar(self, bar: impl View + 'static) -> Self
    pub fn scroll(self) -> Self
    pub fn offset(self, s: Signal<f32>) -> Self
    pub fn overlay(self, v: impl View + 'static) -> Self
    pub fn snackbars(self) -> Self
}
```

The frame of one screen: a column that grows to fill its parent, with an optional bar at the
top, the body under it, and overlays after them.

- `top_bar` takes any view: a [`top_bar`](#top_bar-and-topbar) or the app's own bar. The bar keeps its own height
  and does not scroll with the body. A later call replaces the earlier bar.
- Without `scroll`, the body is a column that fills the room under the bar, with no padding
  and no gap (a list screen, whose list scrolls itself).
- With `scroll`, the body is a column in a `scroll_view`, padded `SPACE.l` on every side with
  its children `SPACE.m` apart. The scroll view keeps a focused field's caret above the
  keyboard when the root pads by `Flex::safe_area`, as it does for any scroll view
  (`a_scrolled_field_stays_above_the_keyboard`).
- `offset` binds the scrolled body's offset to a signal, as `ScrollView::offset` does. It
  does nothing without `scroll`.
- `overlay` adds a view after the body, outside the scroll view. Put a `dialog` here: its
  scrim covers the box it is built in, which is the whole screen, bar included, and the
  `DialogInScrollView` warning does not apply. Each call adds one view, in order.
- `snackbars` wraps the screen in a `snackbar_host`, so `show_snackbar` shows its message on
  this screen.

A scaffold paints nothing, has no accessibility node of its own and adds no safe-area
padding: put `Flex::safe_area` and a background on the app's root, once, and the scaffold
fills what is left. A scaffold in a root without them draws under the system bars and the
keyboard. Nothing is allocated at rest (`a_scaffold_at_rest_allocates_nothing`), and a change
of theme, font scale or bold text rebuilds nothing.

```rust
// From crates/framebind-gallery/src/widgets.rs, shortened.
scaffold((icons_card(), progress_card(), dialog_card(open, island_open)))
    .top_bar(top_bar(g, "Widgets"))
    .scroll()
    .overlay(sample_dialog(open, DialogMotion::Platform))
    .snackbars()
```

### `top_bar` and `TopBar`

```rust
pub fn top_bar(title: impl Into<TextValue>) -> TopBar
impl TopBar {
    pub fn back(self, nav: Navigator) -> Self
    pub fn subtitle(self, s: impl Into<TextValue>) -> Self
    pub fn large(self) -> Self
    pub fn on_back(self, f: impl FnMut() -> bool + 'static) -> Self
    pub fn icon_button(self, icon: IconData, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self
}
```

The title row of a screen, for `Scaffold::top_bar`. The title is in `TypeRole::Headline`, so
accessibility services read it as a heading. The row is centred on the cross axis, its parts
`SPACE.m` apart, padded `SPACE.l` at the sides and `SPACE.s` above and below: the Back
button (48 dp at `Touch` in the default look) starts at the edge a body padded `SPACE.l` starts at, and its 24 dp arrow sits 12 dp
further in, as Material's navigation icon does. The title takes the room between the buttons
and wraps when it is long.

- `back` adds an arrow icon button at the start, named "Back", that calls `Navigator::pop`. It
  follows `Navigator::can_pop`: disabled while the navigator shows its root screen, enabled once
  a screen is pushed, with no rebuild.
- `on_back` asks `f` first when the Back button is pressed (a tap, an accessibility click, Enter or
  Space). `f` returns whether it handled the press: on `true` the bar does not pop, on `false` it
  pops. It is for a screen with a mode that Back leaves before the screen does, such as a
  selection. It does nothing without `back`, and the system Back gesture does not reach it.
- `subtitle` adds a line under the title in `TypeRole::Caption` and `ColorRole::OnSurfaceMuted`.
- `large` draws the title in `TypeRole::Display` (still a heading) in a bar at least `TopBarStyle::large_height` tall (`Controls::top_bar`: 64 dp at `Touch` and 48 dp at `Compact` in the default look), `title_inset` dp from the edge (20 and 28 dp), `SPACE.m` from the end, with `SPACE.xs` above and below. The sizes are read in a binding, so a look or density change lays the bar out again and rebuilds nothing. The title does not collapse on scroll; a page that wants it to scroll away puts the bar first in its scroll content. The standard form is unchanged by it and does not read `TopBarStyle`, and the style's `button_size` is read by no bar: the buttons are `icon_button`s, which draw at `Controls::control_height`. The subtitle and the buttons work as in the standard form.
- `icon_button` adds an icon button at the end, named by `label`, that runs `f` on a tap, an
  accessibility click, or Enter or Space. A bar shows at most two; the third and later are left
  out and counted in a `TopBarButtonsCut` warning (the count is the number left out). The name
  `icon_button` is a recorded exception to rule 82, which names a clickable part of a widget
  `button` (`Dialog::button`): `button` keeps `(label, f)` on every widget, and `icon_button` is
  the widget the bar builds ([D-API-22](../decisions.md#d-api-22)).

Keyboard order is Back, then the icon buttons in the order given; the title is not a stop.
Theme, font scale and bold text change nothing but what the bar draws, and nothing is allocated
at rest (`a_top_bar_at_rest_allocates_nothing`).

```rust
// From crates/framebind-gallery/src/widgets.rs.
top_bar("Inbox")
    .subtitle("3 unread")
    .icon_button(icons::SEARCH, "Search", tap)
    .icon_button(icons::REFRESH_CW, "Refresh", tap)
```

### `window_bar`, `WindowBar` and `BACKDROP_OPACITY`

```rust
pub fn window_bar(title: impl Into<TextValue>) -> WindowBar
pub const BACKDROP_OPACITY: f32 = 0.55;
```

The header bar of a desktop window whose frame the app draws: on GNOME, where the compositor draws none, the Linux host says so through `Env::window_frame` (`WindowFrame::app_draws_frame`) and sets the top of `Env::safe_area` to the bar's height, 47 dp. The bar builds nothing otherwise (a phone, Windows, a compositor that draws the frame) and in full screen. It is placed absolutely over the top of its parent, so it goes last in the app's root, over content that keeps inside the safe area (the desktop gallery hands it to `framebind_gallery::gallery_with_overlay`, which puts it last in the gallery's root). The title sits in the middle in `Title` type; the buttons sit at the sides the desktop's `ButtonLayout` names (GNOME's `button-layout`; the host gives GNOME's default, close only, today), each only when the compositor offers it: Close, Minimize, and Maximize, named Restore while the window is maximised. Those names are US English, as GNOME and KDE use; the widgets hold no localised strings, so an app gives its own with `WindowBar::minimize_name`, `maximize_name`, `restore_name` and `close_name`. The bar is a group named by the title (the core has no header role). Its height is the host's inset at every font scale, since the content below starts there; a long or large title is cut to one line. A double click maximises within the core's double tap, 300 ms (`DOUBLE_TAP_NS`), not the desktop's own interval. A tap on one queues its `WindowRequest` (`BuildCx::window_button`); a drag of the bar queues a move, a double click maximises or restores, and a secondary click opens the window menu (`BuildCx::window_drag_area`). While the window does not have the keyboard, the bar's fill is `Background` in place of `Surface` and its title and buttons are drawn at `BACKDROP_OPACITY`, the backdrop look. Sizes come from the look's `Controls` in both densities; a look, density or dark change rebuilds nothing.

## Icons

### `icon` and `Icon`

```rust
pub fn icon(icon: IconData) -> Icon
impl Icon {
    pub fn size(self, dp: f32) -> Self
    pub fn color(self, role: ColorRole) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
}
```

Draws `icon` (one of `framebind_widgets::icons`, or any `IconData`; see `docs/reference/framebind-text.md`)
as a square tinted with a theme colour.

| Option | Default | Effect |
| --- | --- | --- |
| `Icon::size` | 24 | The side of the square in dp. A size that is not finite or not positive draws nothing. |
| `Icon::color` | `ColorRole::OnSurface` | The tint. |
| `Icon::label` | none | Names the icon for accessibility services. |

- It keeps its size at any font scale: icons are not text.
- **Accessibility:** without a label it is decoration, hidden from services. With a label it
  is an image named by the label. Label an icon that stands alone; leave a label off one that
  text beside it already explains.

### `icon_button` and `IconButton`

```rust
pub fn icon_button(icon: IconData, label: impl Into<TextValue>) -> IconButton
impl IconButton {
    pub fn variant(self, v: ButtonVariant) -> Self
    pub fn on_tap(self, f: impl FnMut() + 'static) -> Self
    pub fn enabled(self, enabled: impl Into<EnabledValue>) -> Self
    pub fn toggled(self, f: impl Fn() -> bool + 'static) -> Self
}
```

A round button showing `icon` at 24 dp in a square target of `Controls::min_target` (48 × 48 dp at `Touch` in the default look) that never shrinks. `label` is
required because there is no visible text: it is the accessible name.

| Option | Default | Effect |
| --- | --- | --- |
| `IconButton::variant` | `ButtonVariant::Plain` (no container) | Colours as for `Button`: the icon takes the label colour of the variant. |
| `IconButton::on_tap` | none | Called on a press end, an accessibility click, or Enter or Space, while enabled. |
| `IconButton::enabled` | always enabled | Enabled while the value (a `Signal<bool>` or a `Memo<bool>`) is true. As `Button::enabled`, the value goes to `BuildCx::bind_enabled`: disabled, it is drawn at opacity 0.38, a touch neither taps nor shows the press colour, Enter and Space go to the system, an accessibility click is refused, and it is out of the focus order. Changing the value rebuilds nothing. |
| `IconButton::toggled` | not a toggle | For a button that switches something on and off: accessibility services read it as pressed while the closure reads true. Nothing changes on screen. |

It is disabled while it has no `on_tap` or its `enabled` value is false. It shows the look's
focus ring while focused, and its variant's hover fill under a mouse pointer, as `Button` does. Role: button, named by `label`.

```rust
// From crates/framebind-gallery/src/widgets.rs.
icon_button(icons::TRASH, || "Delete".to_owned())
    .variant(ButtonVariant::Filled)
    .on_tap(tap)
```

### `icons`

```rust
pub mod icons
pub const ALL: &[IconData]
```

The bundled icons: 53 from Lucide 1.73.0 (ISC licence; the ones Lucide took from Feather are
MIT; see `assets/lucide/LICENSE`). Each is a `pub const NAME: IconData` drawn on a 24-unit
grid with a 2-unit stroke. Only the icons a build names are compiled in. `icons::ALL` lists
every icon, for a gallery or a test; naming it compiles them all in. The module is generated by
`scripts/gen-icons.ts` from `assets/lucide/*.svg`; do not edit it by hand.

| Constant | Lucide name | Constant | Lucide name |
| --- | --- | --- | --- |
| `ARROW_LEFT` | `arrow-left` | `LIST` | `list` |
| `AUDIO_WAVEFORM` | `audio-waveform` | `LOCK` | `lock` |
| `CHECK` | `check` | `LOCK_OPEN` | `lock-open` |
| `CHEVRON_DOWN` | `chevron-down` | `LOG_OUT` | `log-out` |
| `CHEVRON_LEFT` | `chevron-left` | `MENU` | `menu` |
| `CHEVRON_RIGHT` | `chevron-right` | `MINUS` | `minus` |
| `CHEVRON_UP` | `chevron-up` | `MOON` | `moon` |
| `CIRCLE_CHECK` | `circle-check` | `PANEL_LEFT` | `panel-left` |
| `CIRCLE_EXCLAMATION_POINT` | `circle-exclamation-point` | `PENCIL` | `pencil` |
| `COPY` | `copy` | `PLUG` | `plug` |
| `DOWNLOAD` | `download` | `PLUS` | `plus` |
| `ELLIPSIS` | `ellipsis` | `REFRESH_CW` | `refresh-cw` |
| `ELLIPSIS_VERTICAL` | `ellipsis-vertical` | `SEARCH` | `search` |
| `EYE` | `eye` | `SETTINGS` | `settings` |
| `EYE_OFF` | `eye-off` | `SHARE_2` | `share-2` |
| `FILE_TEXT` | `file-text` | `SLIDERS_HORIZONTAL` | `sliders-horizontal` |
| `FLASK_CONICAL` | `flask-conical` | `STAR` | `star` |
| `FOLDER` | `folder` | `SUN` | `sun` |
| `FUNNEL` | `funnel` | `TAG` | `tag` |
| `HAND` | `hand` | `TEXT_CURSOR_INPUT` | `text-cursor-input` |
| `HOUSE` | `house` | `TRASH` | `trash` |
| `IMAGE` | `image` | `TRIANGLE_EXCLAMATION_POINT` | `triangle-exclamation-point` |
| `INFO` | `info` | `TYPE` | `type` |
| `KEY_ROUND` | `key-round` | `UPLOAD` | `upload` |
| `LAYERS` | `layers` | `USER` | `user` |
| `LAYOUT_GRID` | `layout-grid` | `X` | `x` |
| `LINK` | `link` |  |  |

### `illustration`, `Illustration`, `MAX_ILLUSTRATION_LAYERS`, `DEFAULT_ILLUSTRATION_DP` and `MAX_ILLUSTRATION_MASK_PX`

```rust
pub const MAX_ILLUSTRATION_LAYERS: usize = 8;
pub const DEFAULT_ILLUSTRATION_DP: f32 = 128.0;
pub const MAX_ILLUSTRATION_MASK_PX: f32 = 512.0;
pub fn illustration() -> Illustration
impl Illustration {
    pub fn layer(self, icon: IconData, color: ColorRole) -> Self
    pub fn size(self, dp: f32) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
}
```

A picture of several colours, such as the drawing over an empty list: up to
`MAX_ILLUSTRATION_LAYERS` single-colour outlines (`IconData`), drawn on top of one another in the
order they are added, each tinted with its own theme colour. Every layer is drawn as large as the
square, so the outlines of one illustration share one view box. Each layer is a `BuildCx::icon`
element, so its pixels are icon pixels in the grey glyph atlas, wiped when evicted.

| Option | Default | Effect |
| --- | --- | --- |
| `Illustration::layer` | no layers | Adds the outline `icon` in the colour `color` on top of the earlier layers. Past `MAX_ILLUSTRATION_LAYERS` (8) it adds nothing, and the build raises one `IllustrationLayersCut` warning. |
| `Illustration::size` | `DEFAULT_ILLUSTRATION_DP` (128) | The side of the square in dp. Any finite positive size draws whole, on any density (one over `MAX_DP` is laid out at `MAX_DP`). A size that is not finite or not positive draws nothing, as `Icon::size` does. |
| `Illustration::label` | none | Names the illustration for accessibility services: a text or a signal, read again when it changes. |

- It keeps its size at any font scale (it is not text), and a theme switch recolours every layer
  with no rebuild.
- **Accessibility:** without a label it is decoration, hidden from services, as an illustration
  usually sits beside a title that says what it means. With a label it is one image named by the
  label; its layers are never read.
- **Large illustrations:** each layer is rasterised as a mask of at most
  `MAX_ILLUSTRATION_MASK_PX` (512 px) a side, the text painter's own limit (it refuses an icon mask
  over a quarter of its atlas's largest side, 2,048 px). A layer at or under it is drawn as a plain
  icon is, at scale 1: at 128 dp, up to a density of 4. A larger one sits in holder elements whose
  paint transform zooms the 512 px mask to the full size, so it looks softer than one drawn at its
  own size; past 8 times the mask (4,096 px a side, `MAX_TRANSFORM_SCALE`) the holders nest and
  their zooms multiply. The layers' size and the zoom follow `Env::scale`, so a density change
  rebuilds nothing.
- **Atlas use:** in the worst case, 8 layers of 8 different outlines at the 512 px mask take
  2,097,152 texels, 50% of the atlas's 4,194,304, whatever the illustration's size; two such
  illustrations on one screen fill it, and a layer that finds no room is tried again a few frames
  later. A host that gives the painter a smaller atlas (`TextPainter::with_atlas`) can refuse a
  512 px mask: that layer draws nothing, with one `IconTooBig` warning per outline, the first time
  only.

```rust
illustration()
    .layer(icons::FOLDER, ColorRole::Primary)
    .layer(icons::SEARCH, ColorRole::OnSurfaceMuted)
    .size(96.0)
```

## Images

### `image` and `ImageView`

```rust
pub fn image(image: Image) -> ImageView
impl ImageView {
    pub fn content_fit(self, fit: ImageFit) -> Self
    pub fn radius(self, dp: f32) -> Self
    pub fn circle(self) -> Self
    pub fn aspect_ratio(self, ratio: f32) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn placeholder_color(self, role: ColorRole) -> Self
    pub fn on_state(self, f: impl Fn(ImageState) + 'static) -> Self
}
```

A picture from an `Image` (`framebind-core`: an asset, bytes in the library, a file, bytes or
pixels in memory, or the app's loader), shown through core's image element (`BuildCx::image`): the
image cache decodes it off the UI thread at about the size it is drawn, and the frame after its
arrival draws it. The widget is that one element. Its background is the placeholder, bound to the
element's state (`BuildCx::image_state`): it is painted while the state is `ImageState::Loading` or
`Failed` and goes in the frame after the picture first draws, so it does not stay behind a
transparent picture or beside a `Contain` picture.

| Option | Default | Effect |
| --- | --- | --- |
| `ImageView::content_fit` | `ImageFit::Cover` | How the picture fills the box: `Cover` fills it, centred, cropping what passes it (and decodes at the covering size); `Contain` shows it whole, centred; `Fill` stretches it. |
| `ImageView::radius` | 0 | The corner radius in dp, for the picture and the placeholder. |
| `ImageView::circle` | off | Every corner as round as the shorter side allows, so a square box is a circle. It takes the place of `radius`. |
| `ImageView::aspect_ratio` | none | Width over height, as `Flex::aspect_ratio`: the side the layout gives (a column's width, a row's height) sets the other. A ratio that is not finite or not above 0 is ignored. |
| `ImageView::label` | none | Names the picture for accessibility services: a text or a signal, read again when it changes. |
| `ImageView::placeholder_color` | `ColorRole::Fill` | The colour of the box while the picture loads and when it fails. A theme switch repaints it with no rebuild. |
| `ImageView::on_state` | none | Called with each new state after the first `Loading`: `Shown`, `Failed(error)`, or `Loading` again when the picture decodes again after its texture was lost. It runs, untracked, before the frame that found the state ends. |

- **Size:** a picture has no size of its own. With `aspect_ratio` the box takes the width its
  parent gives it and its height from the ratio (in a row, its width from the row's height).
  Without it the box fills its parent: it grows on the parent's main axis and stretches across it,
  so its parent needs a size. It stretches across a parent that centres its children too. A box of
  no area asks the cache for nothing and stays `Loading`.
- **Accessibility:** without a label it is decoration, hidden from services. With a label it is one
  `Role::Image` named by the label.
- **At rest** it asks for no frame and a steady frame with pictures allocates nothing. A picture's
  arrival costs 3 heap operations in the frame that uploads and draws it (the cache's list of
  picture steps, made again since the host took the last one, and 2 for the placeholder's
  binding running again on the new state), and the frame after, in which the placeholder goes,
  none; an eviction it causes adds 1 (`src/tests/image_view.rs`).

```rust
// A 16:9 picture as wide as its column, rounded, named for screen readers.
image(Image::from_asset("images/beach.jpg")?)
    .aspect_ratio(16.0 / 9.0)
    .radius(RADIUS.m)
    .label("A beach at dawn")
```

## Progress

Both indicators draw on a canvas and animate in steps of the frame clock. Their motion asks
for frames only while they are painted and the app is in the foreground, and only when the
picture changes. Once one leaves the screen (culled, covered by another screen, removed) its
drawn frames stop within one step; one last wake that draws nothing can follow up to one step
later, then the app goes idle. The framework does not read the system's "remove animations"
setting, so they always move.

| Indicator | Steps per second | While `Env.power_saving` is true |
| --- | --- | --- |
| Spinner | 8 (one dot per 125 ms; one turn per second) | 8 (unchanged: a slower spinner would look stuck) |
| Indeterminate progress bar | 32 (`SWEEP_FPS`; 31.25 ms steps, a 1500 ms sweep in 48 steps) | 16 (`SLOW_SWEEP_FPS`; 62.5 ms steps, 24 per sweep) |

`Env.power_saving` is host state set by the platform (see `docs/reference/framebind-android.md`).
It is read at each step, untracked: a change applies from the next step, and the segment goes
on from where it is. Every spinner step falls on a bar step at both rates, so a spinner and a
bar on screen together draw 32 frames a second, and 16 while saving power (the spinner's 8
steps fall on the bar's steps; `power_saving_keeps_the_spinner_and_shares_frames`). The rate constants are private and checked at compile time.

### `spinner` and `Spinner`

```rust
pub fn spinner() -> Spinner
impl Spinner {
    pub fn size(self, dp: f32) -> Self
    pub fn label(self, label: impl Into<TextValue>) -> Self
    pub fn text(self, t: impl Into<TextValue>) -> Self
}
```

An indeterminate indicator: eight `Primary` dots on a circle, whose lead dot steps round once
a second with the others fading behind it (the faintest at opacity 0.2). Each dot is 20% of
the side.

| Option | Default | Effect |
| --- | --- | --- |
| `Spinner::size` | 24 | The side of its square, in dp. It never shrinks. |
| `Spinner::label` | "Loading", or the words of `text` | The accessible name, following what `label` reads. Say what is loading when the screen shows more than one. A label wins over the words of `text` as the name. |
| `Spinner::text` | none | Words beside the spinner, in `TypeRole::Label`, following what `t` reads. The spinner and the words are a row `SPACE.s` apart, centred on the cross axis. |

It keeps its size at any font scale. Role: progress indicator. With `text` the words are its
accessible name unless `label` sets another: the progress indicator is the one node, and the
words' own node is hidden, so a screen reader reads one name. Without `text` the spinner is the canvas
alone, with no row around it.

### `progress_bar` and `ProgressBar`

```rust
pub fn progress_bar(value: impl Fn() -> Option<f32> + 'static) -> ProgressBar
impl ProgressBar {
    pub fn label(self, label: impl Into<TextValue>) -> Self
}
```

A 4 dp bar, 100% of its parent's width, with rounded ends: an `Outline` track and a `Primary`
fill.

- `Some(v)` fills the share `v` of the track. `v` is clamped to `0.0..=1.0`; NaN and negative
  zero count as 0. A measured bar asks for no frames.
- `None` shows a segment 40% of the track wide sweeping across it, clipped at the ends, at the
  stepped rates in the table above.

| Option | Default | Effect |
| --- | --- | --- |
| `ProgressBar::label` | "Progress" | The accessible name, following what `label` reads. Say what it measures ("Upload"). |

Accessibility: a progress indicator whose value is the rounded percentage ("40%"), or no
value while indeterminate. A screen reader reads the value where it is; nothing is announced.

```rust
// From crates/framebind-gallery/src/widgets.rs.
let value = signal(Some(0.0_f32));
progress_bar(move || value.get()).label(|| "Sample progress".to_owned())
```

## Dialog

### `dialog` and `Dialog`

```rust
pub fn dialog(
    open: Signal<bool>,
    title: impl Into<TextValue>,
    body: impl View + 'static,
) -> Dialog
impl Dialog {
    pub fn button(self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self
    pub fn dismissible(self, dismissible: bool) -> Self
    pub fn animated(self, animated: bool) -> Self
    pub fn motion(self, motion: DialogMotion) -> Self
}

#[non_exhaustive]
pub enum DialogMotion { Platform, Island } // Platform is the default
```

A modal dialog, shown while `open` is true: a card in the look's `Sheet` material at most 560 dp
wide, with the `overlay` level's radius, line and shadow (20 dp, a 1 dp line and the deep E3 shadow in the default look), `SPACE.xl` padding, centred inside the safe area with a `SPACE.l`
margin, over a `Scrim` that covers the window. The title uses `TypeRole::Headline`; `body`
sits below it; the actions are `Plain` buttons in a row at the end, `SPACE.s` apart.

| Option | Default | Effect |
| --- | --- | --- |
| `Dialog::button` | none | Adds a text button. A tap sets `open` to false, then runs `f`; an `f` that sets `open` back to true keeps the dialog open (no second announcement, focus unchanged). Up to 3; a fourth and later are left out with a `DialogButtonsCut` warning. |
| `Dialog::animated` | true | Whether the dialog moves in and out, with either motion; when false it opens and closes in one frame, at its rest look, as it does while `Env::reduce_motion` is true. |
| `Dialog::motion` | `DialogMotion::Platform` | This dialog's motion, read when it is built: the platform's, or the island ([below](#the-island-motion)). There is no setting for every dialog of an app; each dialog that wants the island passes `.motion(DialogMotion::Island)`. |
| `Dialog::island_spring` | `SpringConfig::new(60.0, 0.7)` | The spring that moves the shape of the island motion, read when the dialog is built; it has no effect with the platform motion. A bad value moves as `SpringConfig` sanitises it (see [the island motion](#the-island-motion)). |
| `Dialog::dismissible` | true | Whether Back and a tap on the scrim close it. When false, only an action or the owner of `open` closes it; Back does nothing while it is open. |

**Where to build it.** Anywhere in a screen, outside any scroll view. It takes no room there, and when
it shows its scrim covers the whole window, the strips under the system bars and a bar beside the
page included, and its card is centred in the window, also from inside a padded page
(`BuildCx::set_covers_window`). An app does nothing for it. One built in the content of a scroll view
goes, scrim and card, when the box around it is scrolled wholly out of view, as a wheel over the scrim
can do. The page can then be read and touched again, while `open` stays true: Back is still the
dialog's, and a tab bar or a sidebar still waits for it. Accessibility services may leave its card out
where it lies outside the view. A dialog built while a scroll view
builds its content raises a `DialogInScrollView` warning; one built later inside a scroll view, by
`bind_children` under it, raises none.

While it is open:

- Touches outside the card reach the scrim, never what is behind it.
- The keyboard focus moves into the card and cannot leave it.
- Accessibility services read only the dialog, named by its title, which is announced
  politely each time it opens.
- Back is the dialog's, dismissible or not, so it never reaches the screen behind.

**Motion.** With `DialogMotion::Platform`, the default, the dialog fades and slides in and out as
Android's Material dialog does (`Animation.Material.Dialog`: `popup_enter_material.xml` and
`popup_exit_material.xml`, read from the android-36 platform with aapt2).

| | Enter | Exit |
| --- | --- | --- |
| Time | 220 ms (`config_activityDefaultDur`) | 150 ms (`config_activityShortDur`) |
| Curve | cubic-bezier(0.2, 0, 0, 1) (`@interpolator/standard`), as `Easing::Standard` | cubic-bezier(0.3, 0, 1, 1) (`@interpolator/standard_accelerate`) |
| Opacity | 0 to 1 | 1 to 0 |
| Card | from 20 dp below its place to its place | from its place to 10 dp above it |

In each direction the scrim, the card's opacity and the card's offset share one progress value.
Nothing scales, and the scrim never moves. A SurfaceFlinger layers trace of the platform's
dialog on the Poco X8 Pro (HyperOS 3, Android 16) matches these values:
[`benchmarks/results/android/2026-12-03-poco-dialog-motion.md`](../../benchmarks/results/android/2026-12-03-poco-dialog-motion.md).
A box round the card, with the card's size and place, binds `Transform::translate`, because a
transform applies to an element's children. At rest the card has no offset (exactly 0) and full
opacity, so a settled dialog is drawn as one with no motion.

The card is hit and read by accessibility services where it is drawn. The fade multiplies the
alpha of each part (the card's fill, its button fills, its text and its shadow are each
translucent mid-fade), so overlapping parts show each other through; Android's window animation
fades the dialog as one layer. Group opacity is a separate gap.

A closing dialog stays drawn until the motion ends, but it is already gone for everything else:
focus has moved back, accessibility services and Back no longer see it, the scrim passes touches
to the page, and a touch on the rising card is swallowed (it triggers nothing). Its
accessibility nodes are there from the first frame of the enter: the dialog is drawn with an
opacity of at least 0.001, which shows nothing (the alpha rounds to 0) but keeps it out of the
rule that leaves an opacity-0 element out of the tree. Opening again during the exit, or closing
during the enter, turns the motion round from the opacity and the offset it has: the new motion
starts there and ends at its own target, so neither jumps (at one opacity the enter's offset and
the exit's differ, so an offset read from the opacity would jump at a turn). While
`Env::reduce_motion` is true (the platform's "Remove animations" setting) the dialog opens and
closes in one frame. A dialog in its exit never dims or takes touches over a dialog that is
open: when another dialog opens during the exit, or is open when this one closes (a chained
dialog), the exit ends at once. `.animated(false)` opens and closes one dialog in one frame,
whatever `Env::reduce_motion` holds.

At rest, before and after the motion, the dialog asks for no frame. A frame of the motion makes
no heap operation: the one pose signal is written in place and the two bindings that read it
(the overlay's opacity and the card's transform) rerun off the heap. That is for a host with no
accessibility service active. A translation moves the boxes a service reads, so every frame of
the motion is an accessibility change and a host with a service active takes it and rebuilds the
tree: 62 heap operations a frame of the enter with the tree built, all of them the rebuild's.
The first frame of the enter makes 15 and the last frame of the exit 12. Pinned in
`framebind-gallery`'s `dialog_motion` tests.

Closing sets `open` to false; the dialog follows `open` whoever sets it. The focus goes back to
the element that had it before, unless something else took it meanwhile, or to nothing if
that element is gone. `body` is built once and stays built while closed, so its state
survives a close and reopen. When its screen goes, the dialog goes with it.

#### The island motion

`.motion(DialogMotion::Island)` is an Apple-style option, not Android's: Android has no such
motion, and `Platform` stays the default. The card grows out of a pill (120 by 36 dp, centred,
8 dp below the top of the safe area) on a spring (by default stiffness 60, damping ratio 0.7,
which overshoots by about 5% of the travel; the maintainer's tuning on the phone: 600 and 160
were too fast, 100 was good, and on 2026-12-05 the maintainer chose 60 with the longer fades below).
`Dialog::island_spring(SpringConfig)` sets another spring for one dialog, as a free value; it
has no effect with the platform motion. A value `SpringConfig` cannot use moves as the spring
it makes of it: a stiffness that is not finite or not above 0 is `SpringConfig::SNAPPY`'s, a
ratio that is not finite or negative is 1, and both are then clamped (stiffness 25 to 1e6, ratio
0.05 to 10). A spring with a low damping ratio swings the shape back under the card after the
content has shown, so the shape is drawn at no less than its progress when the content began to
show, for as long as the content shows: the content never leaves the shape, and the shape holds
there while the spring swings. The default spring never goes under that progress, so the floor
changes nothing for it. A slow spring keeps the dialog asking for a frame on every display refresh
while it moves; on the example card (a 440 dp travel, 120 Hz) a ratio of 10 takes 20.5 s to settle
at stiffness 60 and 31.8 s at stiffness 25 (34.4 s over a 840 dp travel), and a ratio of 0.05 takes
13.6 s at stiffness 60 and 19.2 s at stiffness 25; a longer travel takes longer. Each edge of the shape moves on its own, so the shape goes from
the pill's size and full radius to the card's box and the `overlay` level's radius. The shape's fill and shadow fade in over the
first 35% of the travel, and out over the last 35% of an exit. The card's content fades in over
200 ms once the shape covers it, and on close fades out over 150 ms before the shape shrinks
back into the pill. The two fades and the shape's fade are the same for every spring. The scrim
darkens with the shape. The content is never moved or scaled: it is laid out and hit where it
rests, and the shape is drawn by one canvas behind it.

What it does and costs:

- A settled island dialog is drawn as a settled platform dialog is, byte for byte. At rest it
  asks for no frame and makes no heap operations.
- It is longer than the platform motion: on the default spring the enter of a 358 by 200 dp
  card on the Poco's window ends 0.99 s after the open at 120 Hz and 1.47 s at 60 Hz (it ends
  at the spring's second crossing of the card, where the spring moves by about 0.46 px a frame
  at 120 Hz, under the half pixel the rest rule allows; a frame at 60 Hz, or a longer travel,
  moves it further, and the enter ends later), against 220 ms,
  so it draws more frames. The shape first reaches the card after 0.43 s, and an exit takes
  0.57 s at 120 Hz and 0.58 s at 60 Hz.
- A frame of the shape alone, and a frame in which the content also fades, make no heap
  operation, the same as the platform motion's frame. Some frames make some: the first frame of
  the enter 15 and the frame on which the actions are enabled (the latch) 2; the first frame of
  the exit 14, the frame on which the actions are disabled again 2 and the last frame of the
  exit 12. With an
  accessibility service active the tree is rebuilt on six frames of an open and close, and once
  more, 1 s after the open, where the open's announcement expires (a frame that draws nothing,
  and none is drawn before it), not on every frame as the platform motion's slide does. Pinned in `framebind-widgets`' `island_heap` tests. Against the Compose island twin on the same spring (stiffness 100, which was the default then) it reads ahead on CPU per frame (4.03 against 6.60 ms on the Poco X8 Pro, [`benchmarks/results/android/2026-12-04-poco-island-dialog.md`](../../benchmarks/results/android/2026-12-04-poco-island-dialog.md)) and on GPU power (10.6 against 13.8 mW on a Pixel 8, measured at the first spring's stiffness of 600; not measured at 100 or 60, [`2026-12-04-pixel8-probe5-island.md`](../../benchmarks/results/android/2026-12-04-pixel8-probe5-island.md)).
- Until the content shows (about 0.38 s on the default spring), the action buttons take no tap, key or accessibility
  click, and a touch on the card is taken by a shield. A control in the dialog's own body is
  guarded from touches only; the keyboard and accessibility services can reach it in that time.
- A body that draws into the card's padding can show outside the shape for a few frames.
- The pill sits below the safe area's top, centred. It does not follow a camera cutout or the
  control that opened the dialog.
- In a window of 0 by 0 the island has no place to draw the shape: a few frames after an
  open or a close (five steps of its motion) it ends that motion at once, as
  `Env::reduce_motion` does.
- A tap on the scrim during the enter closes a dismissible dialog, and the shape turns round
  from where it is. `.animated(false)` and `Env::reduce_motion` give a one-frame open and close;
  `Env::power_saving` changes nothing.

Limits:

- Do not show a snackbar while a dialog is open. It paints above the scrim and takes touches,
  but accessibility services and the keyboard cannot reach it.
- A dialog opened from another dialog's action must be built after the one that opens it (or
  opened after the first has closed). Otherwise the focus ends on nothing when it closes.

```rust
// From crates/framebind-gallery/src/widgets.rs: the dialog is a child of the screen's root column.
let open = signal(false);
column((
    top_bar(g, "Widgets"),
    scroll_view((content,)),
    dialog(open, || "Delete note?".to_owned(), text(|| "Nothing is deleted.".to_owned()))
        .button(|| "Cancel".to_owned(), || {})
        .button(|| "Delete".to_owned(), || show_snackbar("Note deleted")),
))
.grow(1.0)
```

## Snackbar

### `snackbar_host` and `SnackbarHost`

```rust
pub fn snackbar_host(content: impl View + 'static) -> SnackbarHost
```

Wraps a screen (`content`, in a column that fills its parent; give `content` `grow(1.0)` to
fill the height) and provides the place where snackbars show: at its bottom, above the safe
area's bottom edge and above the end of a `bars_inset` around it (a floating bar), at most 560 dp
wide. Touches beside a snackbar reach the screen.

- It shows one snackbar at a time; a new one replaces the one showing.
- A snackbar goes after 4 s (10 s with an action), when its action is tapped, or when swiped
  down 32 dp or released downwards faster than 300 dp/s (a shorter swipe springs it back; the spring ends by the half-pixel rule, at the density the bar is drawn at).
- Its timer belongs to the host and goes with it.
- Look: an `OnSurface` bar with the `snackbar` level's corners (12 dp in the default look), line and shadow, the message in `Surface` (`TypeRole::Body`)
  and the action as a pill text button in `Surface` (`TypeRole::Label`, `OnSurfaceMuted` while
  pressed and half of it under a mouse pointer, a focus ring in `Surface` at the look's width, offset and gap), at least `Controls::control_height` tall (never under `Controls::min_target`; the bar and the action alike). In the dark theme the bar is light; it follows the theme and
  the font scale without a rebuild.
- Accessibility: the message is a label and is announced politely when it shows; the action
  is a button.
- Snackbars go to the host built last in the calling app that is still alive. Give each
  screen that shows snackbars its own host. Another `App` on the same thread (a second
  activity, a second window) never gets them: the hosts are kept per app (`app_local`).

### `snackbar`, `Snackbar::button`, `Snackbar::show` and `show_snackbar`

```rust
pub fn snackbar(message: impl Into<TextValue>) -> Snackbar
impl Snackbar {
    pub fn button(self, label: impl Into<TextValue>, f: impl FnOnce() + 'static) -> Snackbar
    pub fn show(self)
}
pub fn show_snackbar(message: impl Into<TextValue>)
```

| Item | What it does |
| --- | --- |
| `snackbar` | A snackbar saying `message`. A closure is read once, when the snackbar shows (the announcement reads the same text). |
| `Snackbar::button` | Adds one button named `label` (a later call replaces it). A tap runs `f` once and dismisses the snackbar, so `f` is an `FnOnce` (a closure that works as a `Dialog::button` handler works here too). A closure label is read once, when the snackbar shows. |
| `Snackbar::show` | Shows it in the live host built last in the calling app, replacing the one showing, and announces the message. With no live host it shows nowhere and raises a `SnackbarWithoutHost` warning. Call it inside the runtime (a handler, an effect, `App::update`). |
| `show_snackbar` | `snackbar(message).show()`. The read of a closure message subscribes nothing, so calling it inside an effect does not rerun the effect when the closure's signals change. |

The message and the button's label take a [`TextValue`](#textvalue). A closure is read once,
when the snackbar shows, and the bar keeps what it gave: a snackbar is shown once and gone, so
its text does not follow a signal.

```rust
// From crates/framebind-gallery/src/widgets.rs.
snackbar("Note deleted")
    .button("Undo", || show_snackbar("Note restored"))
    .show();
```

## Warnings the widgets raise

Widgets report misuse through `framebind_core::warn`, which the host drains with
`App::take_warnings` and logs.

| Kind | Raised by | Count |
| --- | --- | --- |
| `ListRowsCut` | `virtual_list` with more rows than `MAX_DP / row_height` (and, measured, than 1,048,576) | Rows cut. Once per list. |
| `GridCellsCut` | `virtual_grid` whose rows do not all fit in `MAX_DP` | Cells cut at the width it had then. Once per grid. |
| `DialogButtonsCut` | `Dialog::button` called more than 3 times | Buttons left out. |
| `TopBarButtonsCut` | `TopBar::icon_button` called more than 2 times | Icon buttons left out. |
| `SnackbarWithoutHost` | `Snackbar::show` with no live host | 1 per call. |
| `DialogInScrollView` | A `dialog` built while a `scroll_view` builds its content: it goes when the box around it is scrolled out of view, and is still open | 1 per dialog built. A dialog built later under a scroll view (by `bind_children`) is not seen. |
| `DialogOverDialog` | A dialog that opens while another dialog shows, as a chained dialog built before its opener does (it leaves the focus on nothing when it closes) | 1 per opening. |
| `SnackbarUnderDialog` | A snackbar shown while a dialog shows at the next frame: it paints above the scrim but cannot be reached by keyboard or accessibility | 1 per snackbar, at the next frame. A dialog closed by the same handler does not count. |
| `IllustrationLayersCut` | `Illustration::layer` called more than 8 times | Layers left out. 1 per build. |

The last three come from the framework having no window-level overlay layer (a planned piece
of work: `2026-11-13-components-plugins-future`, "A window-level overlay
layer"). They are kept per UI thread; an app that is gone leaves nothing counted.
258 of 258 items in `docs/public-api/framebind-widgets.txt` covered (2026-11-19, with `TextValue` and `Flex::safe_area`)
