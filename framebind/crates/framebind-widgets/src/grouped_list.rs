//! The grouped list: sections of rows, and the rows, which also work alone or in a
//! [`virtual_list`](crate::virtual_list).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, IconData, Justify,
    LayoutStyle, Rgba, Role, Semantics, Signal, View, Visual, app_local, signal,
};

use crate::containers::{Children, hidden};
use crate::focus_ring::hugging_focus_ring;
use crate::hover::{Hover, blended};
use crate::icon::square;
use crate::look::{ThemeSource, theme_source};
use crate::material::MaterialRole;
use crate::theme::{ColorRole, SPACE, Theme, TypeRole};
use crate::{TextValue, icons};

const MEDIUM_WEIGHT: u16 = 500;

/// How far a section's label and count are inset from the group's edges, in dp.
const HEADER_INSET_DP: f32 = 4.0;

const HEADER_GAP_DP: f32 = 8.0;

const TRAILING_ICON_DP: f32 = 16.0;

/// Icon sizes in dp. Tiles below `SMALL_TILE_BELOW_DP` use the small one.
const TILE_ICON_DP: f32 = 18.0;
const SMALL_TILE_ICON_DP: f32 = 13.0;
const SMALL_TILE_BELOW_DP: f32 = 28.0;

const DISABLED_LEADING_OPACITY: f32 = 0.5;

type Reader<T> = Rc<dyn Fn() -> T>;

type BuildRows = Box<dyn FnOnce(&mut BuildCx) -> Vec<ElementId>>;

enum Leading {
    Tile(IconData, ColorRole),
    /// A view in a square of the look's avatar size.
    View(Box<dyn View>),
}

/// Where a row stands in its section.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    index: usize,
    /// The number of rows in the section, or 0 for a row outside one.
    count: usize,
}

impl Place {
    const ALONE: Place = Place { index: 0, count: 0 };
}

/// What a row starts with, which decides where its separator starts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LeadingKind {
    None,
    Tile,
    Slot,
}

/// A row that was built while its section builds, so the section can tell it its place. Rows find
/// their section through the app-local [`Window`] only.
struct Slot {
    id: ElementId,
    place: Signal<Place>,
    leading: LeadingKind,
}

#[derive(Default)]
struct Window {
    open: Cell<bool>,
    slots: RefCell<Vec<Slot>>,
}

/// A section of a grouped list: see [`list_section`].
#[must_use]
pub struct ListSection {
    label: Reader<String>,
    count: Option<Reader<String>>,
    rows: BuildRows,
}

/// A labelled group of rows on the look's card surface, with separators between them.
///
/// A row is a [`list_row`] or any other view, such as a [`switch_row`](crate::switch_row). All rows
/// are built with the section: use a [`virtual_list`](crate::virtual_list) for long lists.
///
/// Screen readers get a list with the name `label` and the number of rows.
///
/// ```
/// use framebind_core::View;
/// use framebind_widgets::{list_row, list_section};
///
/// fn app() -> impl View {
///     list_section(
///         "Account",
///         (
///             list_row("Name").value("Ada"),
///             list_row("Devices").subtitle("2 signed in").chevron().on_tap(|| {}),
///         ),
///     )
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn list_section(label: impl Into<TextValue>, rows: impl Children + 'static) -> ListSection {
    ListSection {
        label: label.into().into_reader(),
        count: None,
        rows: Box::new(move |cx| rows.build_all(cx)),
    }
}

impl ListSection {
    /// A count at the end of the label's line, such as "9".
    pub fn count(mut self, count: impl Into<TextValue>) -> Self {
        self.count = Some(count.into().into_reader());
        self
    }
}

impl View for ListSection {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let ListSection { label, count, rows } = self;
        let source = theme_source(cx);
        let header = build_header(cx, source, &label, count.as_ref());
        let (ids, slots) = build_rows(cx, rows);
        let group = cx.element();
        let mut parts = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            let leading = leading_of(&slots, *id);
            if index > 0 {
                parts.push(build_separator(cx, source, leading));
            }
            parts.push(*id);
        }
        cx.set_children(group, &parts);
        for slot in &slots {
            if let Some(index) = ids.iter().position(|id| *id == slot.id) {
                slot.place.set(Place {
                    index,
                    count: ids.len(),
                });
            }
        }
        cx.bind_layout(group, || LayoutStyle {
            direction: Direction::Column,
            ..LayoutStyle::default()
        });
        cx.bind_visual(group, move || group_visual(source));
        let count = ids.len();
        cx.bind_semantics(group, move || Semantics {
            role: Role::List,
            label: Some(label()),
            set_size: Some(count),
            ..Semantics::default()
        });
        let root = cx.element();
        cx.set_children(root, &[header, group]);
        root
    }
}

/// Builds the rows with the window open. A section inside a row has a window of its own, after
/// which the outer one is put back.
fn build_rows(cx: &mut BuildCx, rows: BuildRows) -> (Vec<ElementId>, Vec<Slot>) {
    let window = app_local::<Window>();
    let outer = (window.open.replace(true), window.slots.take());
    let ids = rows(cx);
    window.open.set(outer.0);
    let slots = window.slots.replace(outer.1);
    (ids, slots)
}

fn leading_of(slots: &[Slot], id: ElementId) -> LeadingKind {
    slots
        .iter()
        .find(|slot| slot.id == id)
        .map_or(LeadingKind::None, |slot| slot.leading)
}

fn group_visual(source: ThemeSource) -> Visual {
    let theme = source.get();
    let card = source.surface(&theme, MaterialRole::Card);
    theme.levels.card.visual(&theme.colors, card).clip(true)
}

/// The label and the count, with the space that separates the section from the one above.
fn build_header(
    cx: &mut BuildCx,
    source: ThemeSource,
    label: &Reader<String>,
    count: Option<&Reader<String>>,
) -> ElementId {
    let header = cx.element();
    let mut parts = vec![caption_text(cx, source, label, Some(MEDIUM_WEIGHT))];
    if let Some(count) = count {
        let spacer = cx.element();
        cx.bind_layout(spacer, || LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        });
        parts.push(spacer);
        parts.push(caption_text(cx, source, count, None));
    }
    cx.set_children(header, &parts);
    cx.bind_layout(header, move || {
        let gap = source.get().controls.list.section_gap;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            padding: Edges {
                top: gap,
                bottom: HEADER_GAP_DP,
                start: HEADER_INSET_DP,
                end: HEADER_INSET_DP,
            },
            ..LayoutStyle::default()
        }
    });
    cx.bind_semantics(header, hidden);
    header
}

fn caption_text(
    cx: &mut BuildCx,
    source: ThemeSource,
    read: &Reader<String>,
    weight: Option<u16>,
) -> ElementId {
    let read = Rc::clone(read);
    cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let mut style = theme.type_scale.get(TypeRole::Caption);
            if let Some(weight) = weight {
                style = style.with_weight(weight);
            }
            (style.text_style(), theme.colors.on_surface_muted)
        },
    )
}

/// The line above a row, starting where that row's text starts.
fn build_separator(cx: &mut BuildCx, source: ThemeSource, below: LeadingKind) -> ElementId {
    let line = cx.element();
    cx.bind_layout(line, move || {
        let controls = source.get().controls;
        LayoutStyle {
            height: Dimension::Dp(controls.separator_width),
            shrink: 0.0,
            margin: Edges {
                start: text_start(&controls.list, below),
                ..Edges::ZERO
            },
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(line, move || {
        Visual::default().background(source.get().colors.get(ColorRole::Separator))
    });
    cx.bind_semantics(line, hidden);
    line
}

/// In dp from the row's edge.
fn text_start(list: &crate::ListStyle, leading: LeadingKind) -> f32 {
    let slot = match leading {
        LeadingKind::None => return list.separator_inset,
        LeadingKind::Tile => list.leading_size,
        LeadingKind::Slot => list.avatar_size,
    };
    list.row_padding + slot + list.leading_gap
}

/// A row: see [`list_row`].
#[must_use]
pub struct ListRow {
    title: Reader<String>,
    subtitle: Option<Reader<String>>,
    value: Option<Reader<String>>,
    chevron: bool,
    leading: Option<Leading>,
    selected: Option<Reader<bool>>,
    on_tap: Option<Box<dyn FnMut()>>,
    enabled: Option<EnabledValue>,
    label: Option<Reader<String>>,
    truncate: bool,
    end_check: bool,
}

/// A row with a title, and optionally a subtitle, a value, a leading icon or view, a chevron and a
/// check. It is at least [`list_row_height`] tall and grows with its text.
///
/// With [`ListRow::on_tap`] a tap, Enter and Space run it and it is a Tab stop. Without it the row
/// takes no input.
///
/// Screen readers get one list item with the title as its name and the subtitle and value as its
/// value ("10,000 rows, 10,000"). In a [`list_section`] it also has its position. Its parts are not
/// read on their own.
pub fn list_row(title: impl Into<TextValue>) -> ListRow {
    ListRow {
        title: title.into().into_reader(),
        subtitle: None,
        value: None,
        chevron: false,
        leading: None,
        selected: None,
        on_tap: None,
        enabled: None,
        label: None,
        truncate: false,
        end_check: true,
    }
}

impl ListRow {
    /// A second line under the title.
    pub fn subtitle(mut self, subtitle: impl Into<TextValue>) -> Self {
        self.subtitle = Some(subtitle.into().into_reader());
        self
    }

    /// A value at the end, before the chevron, such as a count or a time.
    pub fn value(mut self, value: impl Into<TextValue>) -> Self {
        self.value = Some(value.into().into_reader());
        self
    }

    /// A chevron at the end, for a row that opens something.
    pub fn chevron(mut self) -> Self {
        self.chevron = true;
        self
    }

    /// An icon at the start, on a tile in the colour `tile` (`TileBlue`, `TileOrange`,
    /// `TilePurple`, `TileIndigo` or `TileGreen`). Some looks draw all tiles in one colour.
    pub fn icon_tile(mut self, icon: IconData, tile: ColorRole) -> Self {
        self.leading = Some(Leading::Tile(icon, tile));
        self
    }

    /// A view at the start, such as an avatar, in a square of the look's avatar size. Screen
    /// readers skip it. It replaces [`ListRow::icon_tile`].
    pub fn leading(mut self, view: impl View + 'static) -> Self {
        self.leading = Some(Leading::View(Box::new(view)));
        self
    }

    /// Makes the row selectable. While `f` reads true, it has a tinted fill and a check at its end.
    ///
    /// In a long list, let `f` read a memo of `chosen == index`. A new choice then updates two rows
    /// and not all of them.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Rc::new(f));
        self
    }

    /// Whether a selectable row keeps room for a check at its end. On by default. Turn it off when
    /// the leading view shows the choice, such as an avatar with a check.
    pub fn end_check(mut self, on: bool) -> Self {
        self.end_check = on;
        self
    }

    /// Called on a tap, a screen reader's click, Enter or Space.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true. A disabled row ignores all input and its texts are
    /// faint.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// The name for screen readers in place of the title, for a row whose title is short for what
    /// it means ("S2 Card feed: top" for "top").
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Cuts the title and the subtitle to one line each, so the row is exactly [`list_row_height`]
    /// tall. For the rows of a [`virtual_list`](crate::virtual_list).
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
}

/// The space above and below a row's text, in dp. It keeps large text off the row's edge.
const ROW_PAD_Y_DP: f32 = SPACE.xs;

/// The height of a row with `lines` lines of text (1 or 2) at `font_scale`, in dp: the look's row
/// height, or more when the text needs it.
///
/// Use it as the row height of a [`virtual_list`](crate::virtual_list) of
/// [truncated](ListRow::truncate) rows, and build that list again when `Env::font_scale` changes.
pub fn list_row_height(theme: &Theme, font_scale: f32, lines: usize) -> f32 {
    let scale = if font_scale.is_finite() {
        font_scale.max(0.1)
    } else {
        1.0
    };
    let line = |role: TypeRole| {
        let style = theme.type_scale.get(role);
        style.size * style.line_height * scale
    };
    let text = line(TypeRole::Body)
        + if lines >= 2 {
            line(TypeRole::Caption)
        } else {
            0.0
        };
    (text + 2.0 * ROW_PAD_Y_DP).max(minimum_height(theme, lines))
}

fn minimum_height(theme: &Theme, lines: usize) -> f32 {
    let list = theme.controls.list;
    let tokens = if lines >= 2 {
        list.two_line_height
    } else {
        list.one_line_height
    };
    tokens.max(theme.controls.min_target)
}

#[derive(Clone)]
struct Shared {
    source: ThemeSource,
    enabled: Option<EnabledValue>,
    selected: Option<Reader<bool>>,
    pressed: Signal<bool>,
    hover: Hover,
    place: Signal<Place>,
}

impl Shared {
    fn is_enabled(&self) -> bool {
        self.enabled.is_none_or(EnabledValue::get)
    }

    fn is_selected(&self) -> bool {
        self.selected.as_ref().is_some_and(|read| read())
    }
}

impl View for ListRow {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let ListRow {
            title,
            subtitle,
            value,
            chevron,
            leading,
            selected,
            on_tap,
            enabled,
            label,
            truncate,
            end_check,
        } = self;
        let shared = Shared {
            source: theme_source(cx),
            enabled,
            selected,
            pressed: signal(false),
            hover: Hover::new(),
            place: signal(Place::ALONE),
        };
        let root = cx.element();
        let kind = match &leading {
            None => LeadingKind::None,
            Some(Leading::Tile(..)) => LeadingKind::Tile,
            Some(Leading::View(_)) => LeadingKind::Slot,
        };
        let mut parts = Vec::new();
        if let Some(leading) = leading {
            parts.push(build_leading(cx, &shared, leading));
        }
        parts.push(build_words(
            cx,
            &shared,
            &title,
            subtitle.as_ref(),
            truncate,
        ));
        if let Some(value) = &value {
            parts.push(trailing_text(cx, &shared, value));
        }
        if chevron {
            parts.push(trailing_icon(cx, &shared, icons::CHEVRON_RIGHT, |s| {
                s.source.get().colors.on_surface_faint
            }));
        }
        if shared.selected.is_some() && end_check {
            let on = shared.clone();
            parts.push(trailing_icon(cx, &shared, icons::CHECK, move |s| {
                if on.is_selected() {
                    let theme = s.source.get();
                    theme.colors.get(theme.controls.tinted_ink)
                } else {
                    Rgba(0, 0, 0, 0)
                }
            }));
        }
        cx.set_children(root, &parts);
        bind_row_layout(cx, root, &shared, subtitle.is_some());
        bind_row_visual(cx, root, &shared);
        wire_input(cx, root, &shared, on_tap);
        let words = Words {
            title,
            label,
            subtitle,
            value,
        };
        bind_row_semantics(cx, root, &shared, words);
        let window = app_local::<Window>();
        if window.open.get() {
            window.slots.borrow_mut().push(Slot {
                id: root,
                place: shared.place,
                leading: kind,
            });
        }
        root
    }
}

/// The texts a row gives to screen readers.
struct Words {
    title: Reader<String>,
    label: Option<Reader<String>>,
    subtitle: Option<Reader<String>>,
    value: Option<Reader<String>>,
}

fn bind_row_semantics(cx: &mut BuildCx, root: ElementId, shared: &Shared, words: Words) {
    let shared = shared.clone();
    cx.bind_semantics(root, move || {
        let place = shared.place.get();
        let said = match (&words.subtitle, &words.value) {
            (Some(subtitle), Some(value)) => Some(format!("{}, {}", subtitle(), value())),
            (Some(only), None) | (None, Some(only)) => Some(only()),
            (None, None) => None,
        };
        let name = words.label.as_ref().unwrap_or(&words.title);
        Semantics {
            role: Role::ListItem,
            label: Some(name()),
            value: said,
            selected: shared.selected.as_ref().map(|read| read()),
            position: (place.count > 0).then_some(place.index),
            set_size: (place.count > 0).then_some(place.count),
            disabled: !shared.is_enabled(),
            ..Semantics::default()
        }
    });
}

/// A row without a tap takes no touch and shows no hover.
fn wire_input(
    cx: &mut BuildCx,
    root: ElementId,
    shared: &Shared,
    on_tap: Option<Box<dyn FnMut()>>,
) {
    let Some(on_tap) = on_tap else {
        return;
    };
    if let Some(value) = shared.enabled {
        cx.bind_enabled(root, value);
    }
    let pressed = shared.pressed;
    cx.on_press_change(root, move |down| pressed.set(down));
    let shown = shared.clone();
    shared
        .hover
        .follow_while(cx, root, move || shown.is_enabled());
    cx.on_tap(root, on_tap);
}

fn bind_row_layout(cx: &mut BuildCx, root: ElementId, shared: &Shared, two_lines: bool) {
    let source = shared.source;
    cx.bind_layout(root, move || {
        let theme = source.get();
        let list = theme.controls.list;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            gap: list.leading_gap,
            padding: Edges {
                start: list.row_padding,
                end: list.row_padding,
                top: ROW_PAD_Y_DP,
                bottom: ROW_PAD_Y_DP,
            },
            min_height: Dimension::Dp(minimum_height(&theme, if two_lines { 2 } else { 1 })),
            ..LayoutStyle::default()
        }
    });
}

/// The fill by state, the group's corners on the first and last row, and the focus ring.
fn bind_row_visual(cx: &mut BuildCx, root: ElementId, shared: &Shared) {
    let shared = shared.clone();
    cx.bind_visual(root, move || {
        let theme = shared.source.get();
        let c = theme.colors;
        let (rest, lit, pressed) = if shared.is_selected() {
            (
                Some(c.accent_tint),
                c.accent_tint_strong,
                c.accent_tint_strong,
            )
        } else {
            (None, c.hover, c.fill_pressed)
        };
        let hover = shared.hover.strength(shared.is_enabled());
        let fill = if shared.pressed.get() {
            Some(pressed)
        } else {
            blended(rest, lit, hover)
        };
        let place = shared.place.get();
        // A row in no section, as in a virtual list, has no group corners to follow.
        let edge = if place.count == 0 {
            0.0
        } else {
            theme.levels.card.radius
        };
        let (top, bottom) = (
            if place.index == 0 { edge } else { 0.0 },
            if place.index + 1 == place.count {
                edge
            } else {
                0.0
            },
        );
        let visual = Visual::default()
            .background(fill)
            .radii([top, top, bottom, bottom]);
        hugging_focus_ring(visual, &theme)
    });
}

fn build_leading(cx: &mut BuildCx, shared: &Shared, leading: Leading) -> ElementId {
    let source = shared.source;
    let slot = cx.element();
    let on = shared.clone();
    let tile = match leading {
        Leading::Tile(icon, role) => {
            let glyph = cx.icon(icon, TILE_ICON_DP, move || source.get().colors.on_tile);
            cx.set_children(slot, &[glyph]);
            cx.bind_layout(glyph, move || icon_layout(&source.get().controls.list));
            Some(role)
        }
        Leading::View(view) => {
            let inner = view.build(cx);
            cx.set_children(slot, &[inner]);
            None
        }
    };
    cx.bind_layout(slot, move || {
        let list = source.get().controls.list;
        let side = if tile.is_some() {
            list.leading_size
        } else {
            list.avatar_size
        };
        LayoutStyle {
            width: Dimension::Dp(side),
            height: Dimension::Dp(side),
            shrink: 0.0,
            align_items: Align::Center,
            justify: Justify::Center,
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(slot, move || {
        let theme = source.get();
        let opacity = if on.is_enabled() {
            1.0
        } else {
            DISABLED_LEADING_OPACITY
        };
        let Some(role) = tile else {
            return Visual::default().opacity(opacity);
        };
        let list = theme.controls.list;
        Visual::default()
            .background(theme.colors.get(role))
            .radii([list.tile_radius; 4])
            .border(
                list.tile_line
                    .map(|(width, line)| (width, theme.colors.get(line))),
            )
            .opacity(opacity)
    });
    cx.bind_semantics(slot, hidden);
    slot
}

fn icon_layout(list: &crate::ListStyle) -> LayoutStyle {
    let side = if list.leading_size < SMALL_TILE_BELOW_DP {
        SMALL_TILE_ICON_DP
    } else {
        TILE_ICON_DP
    };
    square(side)
}

fn build_words(
    cx: &mut BuildCx,
    shared: &Shared,
    title: &Reader<String>,
    subtitle: Option<&Reader<String>>,
    truncate: bool,
) -> ElementId {
    let words = cx.element();
    let mut lines = vec![word(cx, shared, title, TypeRole::Body, truncate)];
    if let Some(subtitle) = subtitle {
        lines.push(word(cx, shared, subtitle, TypeRole::Caption, truncate));
    }
    cx.set_children(words, &lines);
    cx.bind_layout(words, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        min_width: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    cx.bind_semantics(words, hidden);
    words
}

fn word(
    cx: &mut BuildCx,
    shared: &Shared,
    read: &Reader<String>,
    role: TypeRole,
    truncate: bool,
) -> ElementId {
    let (shared, read) = (shared.clone(), Rc::clone(read));
    cx.text(
        move || read(),
        move || {
            let theme = shared.source.get();
            let mut style = theme.type_scale.get(role);
            let color = if role == TypeRole::Body {
                style = style.with_weight(MEDIUM_WEIGHT);
                theme.colors.on_surface
            } else {
                theme.colors.on_surface_muted
            };
            let color = if shared.is_enabled() {
                color
            } else {
                theme.colors.on_surface_faint
            };
            let text = style.text_style();
            (text.with_max_lines(truncate.then_some(1)), color)
        },
    )
}

fn trailing_text(cx: &mut BuildCx, shared: &Shared, read: &Reader<String>) -> ElementId {
    let (shared, read) = (shared.clone(), Rc::clone(read));
    let text = cx.text(
        move || read(),
        move || {
            let theme = shared.source.get();
            let color = if shared.is_enabled() {
                theme.colors.on_surface_muted
            } else {
                theme.colors.on_surface_faint
            };
            (
                theme
                    .type_scale
                    .get(TypeRole::Caption)
                    .text_style()
                    .with_max_lines(Some(1)),
                color,
            )
        },
    );
    cx.bind_semantics(text, hidden);
    text
}

fn trailing_icon(
    cx: &mut BuildCx,
    shared: &Shared,
    icon: IconData,
    color: impl Fn(&Shared) -> Rgba + 'static,
) -> ElementId {
    let shared = shared.clone();
    let glyph = cx.icon(icon, TRAILING_ICON_DP, move || color(&shared));
    cx.bind_semantics(glyph, hidden);
    glyph
}
