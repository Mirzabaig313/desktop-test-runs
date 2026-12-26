//! The grouped list: [`list_section`] is a labelled group of rows on the card level, and
//! [`list_row`] is a row with a title, an optional subtitle and value, a leading icon tile or
//! view, and a chevron. A row works alone too, and in a [`virtual_list`](crate::virtual_list)
//! at the height [`list_row_height`] gives.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, IconData, Justify,
    LayoutStyle, Rgba, Role, Semantics, Signal, View, Visual, app_local, signal,
};

use crate::containers::{Children, hidden};
use crate::focus_ring::hugging_focus_ring;
use crate::hover::{Hover, blended};
use crate::look::{ThemeSource, theme_source};
use crate::material::MaterialRole;
use crate::theme::{ColorRole, SPACE, Theme, TypeRole};
use crate::{TextValue, icons};

/// The weight of a row's title and of a section's label.
const MEDIUM_WEIGHT: u16 = 500;

/// How far a section's label and count sit in from the group's edge, in dp.
const HEADER_INSET_DP: f32 = 4.0;

/// The space between a section's label and its group, in dp.
const HEADER_GAP_DP: f32 = 8.0;

/// The side of a row's chevron and check, in dp.
const TRAILING_ICON_DP: f32 = 16.0;

/// The side of the icon in a tile of 28 dp or more, and in a smaller one, in dp.
const TILE_ICON_DP: f32 = 18.0;
const SMALL_TILE_ICON_DP: f32 = 13.0;
const SMALL_TILE_BELOW_DP: f32 = 28.0;

/// The opacity of a disabled row's leading tile or view.
const DISABLED_LEADING_OPACITY: f32 = 0.5;

type Reader<T> = Rc<dyn Fn() -> T>;

/// A section's rows, built when the section is.
type BuildRows = Box<dyn FnOnce(&mut BuildCx) -> Vec<ElementId>>;

/// What sits at the start of a row.
enum Leading {
    /// An icon in a tile coloured by a role.
    Tile(IconData, ColorRole),
    /// Any view, in a square slot of the look's avatar size.
    View(Box<dyn View>),
}

/// Where a row stands in its section, for its corners, its separator and its accessibility.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    index: usize,
    /// The number of children in the section; 0 for a row that is in none.
    count: usize,
}

impl Place {
    const ALONE: Place = Place { index: 0, count: 0 };
}

/// How wide the leading part of a row is, which sets where its separator starts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LeadingKind {
    None,
    Tile,
    Slot,
}

/// A row built while a section builds its children, so the section can tell it its place and
/// draw the separator at its text. Kept in the app, because a row finds the section it is built
/// by only through this window.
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

/// A labelled group of rows on the look's card level: the label and an optional count above it,
/// the rows inside, a separator between two rows that starts at the text of the row below it
/// (the row's padding, its leading part and the gap after it) and stops short of the end. The
/// group clips its rows, and the first and last row take the group's corners when they are
/// pressed or selected.
///
/// Rows are [`list_row`]s or any other view (a [`switch_row`](crate::switch_row)): a view that is
/// not a row has its separator at the look's `ListStyle::separator_inset`. The rows are built
/// with the section and not later.
///
/// To accessibility services it is a list named by the label with as many items as it has rows;
/// the visible label and count are not read again.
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
    /// A count at the end of the label's line, in the muted text colour ("9").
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

/// Builds the section's rows with the window open, and returns them with the rows that took a
/// place. A section inside a row's leading view would have its own window: the outer one is put
/// back.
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

/// The group's look: the card material at the card level, clipped to its box.
fn group_visual(source: ThemeSource) -> Visual {
    let theme = source.get();
    let card = source.surface(&theme, MaterialRole::Card);
    theme.levels.card.visual(&theme.colors, card).clip(true)
}

/// The label line: the section's label in the caption type at weight 500 and the count at the
/// end, both muted, with the space above that separates a section from the one before it.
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

/// A caption line in the muted colour, at `weight` when given.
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

/// The line between two rows, `separator_width` tall, starting where the row below's text
/// starts.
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

/// Where a row's text starts, in dp from its edge.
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

/// A row with a title. A row grows with its text at a large font scale, and is
/// [`list_row_height`] tall at least: 56 dp with one line and 68 with a subtitle in the default
/// look at `Touch`. Its parts are the leading icon tile or view ([`ListRow::icon_tile`],
/// [`ListRow::leading`]), the title in the body type at weight 500, the subtitle under it in the
/// caption type, a value ([`ListRow::value`]), a chevron ([`ListRow::chevron`]) and, for a row
/// that can be selected, a check ([`ListRow::selected`]).
///
/// With [`ListRow::on_tap`] it is a button-like row: a tap, Enter and Space run it, it is a Tab
/// stop, and it fills with `FillPressed` while pressed. Without it the row is plain text and
/// takes no touch and no focus.
///
/// To accessibility services it is a list item named by its title (or by [`ListRow::label`]),
/// with its position and the set size when it is in a [`list_section`], its subtitle and value
/// as its value ("10,000 rows, 10,000"), and `selected` when it can be selected. The leading
/// part, the texts, the chevron and the check are not nodes of their own. A tap is its click
/// action.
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
    /// A second line under the title, in the muted caption type.
    pub fn subtitle(mut self, subtitle: impl Into<TextValue>) -> Self {
        self.subtitle = Some(subtitle.into().into_reader());
        self
    }

    /// A value at the end, before the chevron: a count, a time. Caption type, muted.
    pub fn value(mut self, value: impl Into<TextValue>) -> Self {
        self.value = Some(value.into().into_reader());
        self
    }

    /// A chevron at the end, which says the row opens something.
    pub fn chevron(mut self) -> Self {
        self.chevron = true;
        self
    }

    /// An icon tile at the start: `icon` in the `OnTile` colour on a tile filled with `tile`,
    /// one of the tile roles (`TileBlue`, `TileOrange`, `TilePurple`, `TileIndigo` and
    /// `TileGreen`). A look that does not colour its tiles draws every tile role the same.
    pub fn icon_tile(mut self, icon: IconData, tile: ColorRole) -> Self {
        self.leading = Some(Leading::Tile(icon, tile));
        self
    }

    /// Any view at the start, such as an avatar, in a square slot of the look's avatar size. It
    /// is not read by accessibility services. It replaces [`ListRow::icon_tile`].
    pub fn leading(mut self, view: impl View + 'static) -> Self {
        self.leading = Some(Leading::View(Box::new(view)));
        self
    }

    /// Makes the row one that can be selected, and says whether it is while `f` reads true: the
    /// accent tint fills it and a check shows at its end ([`ListRow::end_check`] turns it off).
    /// Make `f` read a memo of `chosen == index`, so a change of the choice runs two rows and not
    /// all of them.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Rc::new(f));
        self
    }

    /// Whether a selectable row draws a check at its end while it is selected, and keeps room for
    /// it on every row (on by default). `end_check(false)` draws none and keeps no room, so the
    /// value and the chevron sit at the row's padding: for a row whose leading view shows the
    /// choice itself, such as an avatar with a check. The tint and the accessibility state stay.
    pub fn end_check(mut self, on: bool) -> Self {
        self.end_check = on;
        self
    }

    /// Called when the row is tapped, clicked by a screen reader, or activated with Enter or
    /// Space.
    pub fn on_tap(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true, as [`Button::enabled`](crate::Button::enabled): while
    /// it is false a touch, Enter and Space and an accessibility click do nothing, and the
    /// row's texts are drawn in the faint colour.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }

    /// The name accessibility services read, in place of the title, for a row whose shown text
    /// is shorter than what it says ("top" for "S2 Card feed: top"). The row keeps its role, its
    /// position and the set size.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Cuts the title and the subtitle to one line each, with an ellipsis, so the row is as
    /// tall as [`list_row_height`] says whatever the text. For a row of a
    /// [`virtual_list`](crate::virtual_list), whose rows have one height.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
}

/// The vertical space above and below a row's text, in dp: what keeps text from touching the
/// row's edge at a large font scale. The look's row height is a minimum over it.
const ROW_PAD_Y_DP: f32 = SPACE.xs;

/// The height of a row with `lines` lines of text (1 or 2) at `font_scale`, in dp: the look's row
/// height (`ListStyle::one_line_height` or `two_line_height`, and never under the smallest
/// target), or the title's and the subtitle's lines at the font scale and the row's vertical
/// space, whichever is more. A [`virtual_list`](crate::virtual_list) of [`truncated`](
/// ListRow::truncate) rows gives this as its row height and builds the list again when the font
/// scale changes, so no row clips. The font scale is `Env::font_scale`.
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

/// The row height the look gives with no font scale.
fn minimum_height(theme: &Theme, lines: usize) -> f32 {
    let list = theme.controls.list;
    let tokens = if lines >= 2 {
        list.two_line_height
    } else {
        list.one_line_height
    };
    tokens.max(theme.controls.min_target)
}

/// What the parts of one row share.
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

/// The texts a row says to accessibility services.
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

/// The tap, the press and hover states and the enabled gate. A row without a tap takes no touch and
/// shows no hover.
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

/// The row's layout: the list's height as a minimum, padding at the sides, its parts in a row.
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

/// The row's look: the fill by state, the group's corners on the first and last row, and a focus
/// ring that hugs the row.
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
        // A row in no section (count 0), as in a virtual list, has no group corners to follow.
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

/// The leading tile, or the slot of a view.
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

/// The size of a tile's icon: the large one in a tile of 28 dp or more.
fn icon_layout(list: &crate::ListStyle) -> LayoutStyle {
    let side = if list.leading_size < SMALL_TILE_BELOW_DP {
        SMALL_TILE_ICON_DP
    } else {
        TILE_ICON_DP
    };
    LayoutStyle {
        width: Dimension::Dp(side),
        height: Dimension::Dp(side),
        shrink: 0.0,
        ..LayoutStyle::default()
    }
}

/// The title and the subtitle in a column that takes what the trailing parts leave.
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

/// One line of the row's text: the title (the body type at weight 500) in the text colour, the
/// subtitle (the caption type) muted; both faint while the row is disabled.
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

/// The value at the end: one line of caption type, muted.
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

/// A chevron or a check at the end, drawn in the colour `color` gives.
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
