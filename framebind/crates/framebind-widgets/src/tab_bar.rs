//! The bottom tab bar: a few icons with labels, one of them chosen. [`tab_bar`] builds it from
//! [`TabBar::tab`] calls.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, IconData, Justify, LayoutStyle, Memo,
    Position, Rgba, Role, Semantics, Signal, TextStyle, View, Visual, memo, signal, untrack,
};

use crate::TextValue;
use crate::containers::hidden;
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended, over};
use crate::legible::legible;
use crate::look::{ThemeSource, theme_source};
use crate::material::MaterialRole;
use crate::overlay_warnings::held_by_dialog;
use crate::theme::{ColorRole, RADIUS, Theme, TypeRole};

/// The most tabs a [`tab_bar`] shows. Tabs past it are left out: a bar with more than five items
/// has no room for their labels, and the rest belong in a menu.
pub const MAX_TABS: usize = 5;

/// The space above the items of an attached bar (the look draws the items from the bar's top),
/// in dp.
const ATTACHED_TOP_DP: f32 = 10.0;

/// The space between a tab's pill and its label, in dp.
const LABEL_GAP_DP: f32 = 4.0;

/// The width a floating bar gives each tab, in dp, when the window has room: the bar hugs its
/// tabs at this width each (four tabs fill a phone's width between the margins) and is centred
/// in a wider window, as Apple's floating tab bar is. It grows with the text size
/// (`Env::font_scale` above 1), so a large accessibility size leaves the labels room.
const FLOATING_TAB_DP: f32 = 90.0;

/// The widest a floating bar grows, in dp, however wide the window.
const MAX_FLOATING_BAR_DP: f32 = 480.0;

/// The space between a tab's icon and its label inside a pill, in dp.
const IN_PILL_GAP_DP: f32 = 2.0;

type Reader = Rc<dyn Fn() -> String>;
type OpenHandler = Box<dyn FnMut(usize)>;

/// One tab's settings: see [`TabBar::tab`].
#[derive(Clone, Copy, Default)]
#[must_use]
pub struct TabItem {
    icon: Option<IconData>,
}

impl TabItem {
    /// The icon drawn above the label.
    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// A tab as the bar keeps it.
#[derive(Clone)]
struct Tab {
    label: Reader,
    icon: Option<IconData>,
}

/// A tab bar: see [`tab_bar`].
#[must_use]
pub struct TabBar {
    selected: Signal<usize>,
    tabs: Vec<Tab>,
    on_open: Option<OpenHandler>,
    label: Option<Reader>,
    hidden: Option<Box<dyn Fn() -> bool>>,
}

/// A bottom tab bar over `selected`, the index of the chosen tab. Add tabs with
/// [`TabBar::tab`]; at most [`MAX_TABS`] are shown.
///
/// A tap, a screen reader's click or Enter or Space on a tab writes its index to `selected`, then
/// calls [`TabBar::on_open`], also for the tab already chosen. The bar reads `selected` per tab,
/// so a choice repaints the two tabs that change and nothing else.
///
/// The look's [`TabBarStyle`](crate::TabBarStyle) (`Controls::tab_bar`) decides the shape. A bar
/// with no side inset is attached to the screen's bottom edge: `Surface` with a `Separator` line on
/// top, the chosen tab's icon in an [`AccentTint`](ColorRole::AccentTint) pill (a 56 x 30 pill and
/// 22 dp icons in the default look). A bar with a side inset floats as a capsule on the look's
/// `Bar` material, with the label inside the chosen tab's pill: centred, 90 dp wide a tab (times
/// the text scale when it is above 1), at least the side inset from each side and at most 480 dp
/// wide. That pill is opaque, and glass under the other tabs is held to a tone their labels can be
/// read on, at rest and under the pointer, so in the Glass look labels and icons keep 3:1 over any
/// page. An app's own label colour does too, unless it is a middle grey that reads on neither dark nor
/// light glass, or the app's own `Hover` hides it. Either way the bar keeps
/// [`Env::safe_area`](framebind_core::Env::safe_area)'s bottom edge clear: an attached bar grows
/// to draw under it, a floating one rests above it. Put the bar outside any box that pads the safe
/// area itself. The same sizes hold at both densities.
///
/// To accessibility services it is a tab list named "Tabs" ([`TabBar::label`]), with the number of
/// tabs, holding one tab per tab of the bar, each marked selected or not and with its position in
/// the set. The tabs are one Tab stop (a focus group): Tab enters at the chosen tab and leaves in
/// one step, the arrow keys move between the tabs and stop at the ends, and Enter or Space chooses
/// the one that has the focus.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{column, icons, spacer, tab_bar, text};
///
/// fn app() -> impl View {
///     let tab = signal(0_usize);
///     column((
///         text(move || if tab.get() == 0 { "Home".to_owned() } else { "Settings".to_owned() }),
///         spacer(),
///         tab_bar(tab)
///             .tab("Home", |t| t.icon(icons::HOUSE))
///             .tab("Settings", |t| t.icon(icons::SETTINGS)),
///     ))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn tab_bar(selected: Signal<usize>) -> TabBar {
    TabBar {
        selected,
        tabs: Vec::new(),
        on_open: None,
        label: None,
        hidden: None,
    }
}

impl TabBar {
    /// Adds a tab named `label`. `tab` is called once, now, with a new [`TabItem`] and returns it
    /// with its settings (`|t| t.icon(icons::HOUSE)`; `|t| t` for none).
    pub fn tab(
        mut self,
        label: impl Into<TextValue>,
        tab: impl FnOnce(TabItem) -> TabItem,
    ) -> Self {
        if self.tabs.len() < MAX_TABS {
            let item = tab(TabItem::default());
            self.tabs.push(Tab {
                label: label.into().into_reader(),
                icon: item.icon,
            });
        }
        self
    }

    /// Called with the index of a tab that is tapped, clicked by a screen reader or activated
    /// with Enter or Space, after `selected` is written. It is also called for the tab that is
    /// already chosen, so a page can pop to its root.
    pub fn on_open(mut self, f: impl FnMut(usize) + 'static) -> Self {
        self.on_open = Some(Box::new(f));
        self
    }

    /// The name of the whole bar for accessibility services, in place of "Tabs".
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Hides the bar while `f` reads true: it takes no room, draws nothing, takes no touch, and
    /// is not in the accessibility tree or the Tab order. Showing it builds it again, so a tab
    /// that has the focus loses it. The app owns the condition; for a bar that goes while the
    /// soft keyboard is up, read `Env::keyboard_inset` (above 0 while it shows), not the safe
    /// area's bottom edge, which holds the keyboard and the system bars together.
    pub fn hidden(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.hidden = Some(Box::new(f));
        self
    }
}

/// What the bar's parts share.
struct Shared {
    selected: Signal<usize>,
    tabs: Vec<Tab>,
    on_open: RefCell<Option<OpenHandler>>,
    name: Reader,
}

impl View for TabBar {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let TabBar {
            selected,
            tabs,
            on_open,
            label,
            hidden,
        } = self;
        let shared = Rc::new(Shared {
            selected,
            tabs,
            on_open: RefCell::new(on_open),
            name: label.unwrap_or_else(|| Rc::new(|| "Tabs".to_owned())),
        });
        let Some(hidden) = hidden else {
            return build_bar(cx, &shared);
        };
        // A wrapper that holds the bar while it shows, and an empty box no layout counts while
        // it does not.
        let hide = memo(hidden);
        let slot = cx.element();
        // The bar's own box takes touches: the margin a floating bar keeps around it in the slot
        // lets them through to what lies under it.
        cx.set_pass_through(slot, true);
        cx.bind_layout(slot, move || {
            if hide.get() {
                LayoutStyle {
                    position: Position::Absolute,
                    width: Dimension::Dp(0.0),
                    height: Dimension::Dp(0.0),
                    ..LayoutStyle::default()
                }
            } else {
                // A column, so a floating bar centres itself across it.
                LayoutStyle {
                    direction: Direction::Column,
                    ..LayoutStyle::default()
                }
            }
        });
        cx.bind_children(slot, move |cx| {
            if hide.get() {
                return Vec::new();
            }
            vec![untrack(|| build_bar(cx, &shared))]
        });
        slot
    }
}

/// Whether the look floats the bar as a capsule.
fn floats(theme: &Theme) -> bool {
    theme.controls.tab_bar.side_inset > 0.0
}

/// The bar: a column of the separator line (attached bars) and the row of tabs, one focus group.
fn build_bar(cx: &mut BuildCx, shared: &Rc<Shared>) -> ElementId {
    let source = theme_source(cx);
    let safe_area = cx.env().safe_area;
    let root = cx.element();
    let line = separator_line(cx, source);
    let row = cx.element();
    let tabs: Vec<_> = (0..shared.tabs.len())
        .map(|index| build_tab(cx, shared, source, index))
        .collect();
    cx.set_children(row, &tabs);
    bind_row(cx, row, source);
    cx.set_children(root, &[line, row]);
    cx.set_focus_group(root, true);
    bind_root(cx, root, (source, safe_area), shared.tabs.len());
    let (name, count) = (Rc::clone(&shared.name), shared.tabs.len());
    cx.bind_semantics(root, move || Semantics {
        role: Role::TabList,
        label: Some(name()),
        set_size: Some(count),
        ..Semantics::default()
    });
    root
}

/// The bar's box: the look's `Bar` material (`Surface` in the default look), a capsule when it
/// floats, its height and the bottom edge it keeps clear. Glass is held to what the labels of the
/// tabs not chosen can be read on ([`legible`]); the chosen tab has its pill for that.
fn bind_root(
    cx: &mut BuildCx,
    root: ElementId,
    (source, safe_area): (ThemeSource, Signal<Edges>),
    tabs: usize,
) {
    let (window, font_scale) = (cx.env().window_size, cx.env().font_scale);
    cx.bind_layout(root, move || {
        let theme = source.get();
        let style = theme.controls.tab_bar;
        let inset = safe_area.get().bottom;
        if floats(&theme) {
            // As wide as its tabs at `FLOATING_TAB_DP` each, grown with the text size, within the
            // window's width less the margins and within `MAX_FLOATING_BAR_DP`.
            let room = window.get().width - 2.0 * style.side_inset;
            let grown = font_scale.get();
            let grown = if grown.is_finite() {
                grown.max(1.0)
            } else {
                1.0
            };
            let width = (tabs as f32 * FLOATING_TAB_DP * grown)
                .min(MAX_FLOATING_BAR_DP)
                .min(room)
                .max(0.0);
            LayoutStyle {
                direction: Direction::Column,
                margin: Edges {
                    start: style.side_inset,
                    end: style.side_inset,
                    bottom: style.bottom_inset.max(inset),
                    ..Edges::ZERO
                },
                min_height: Dimension::Dp(style.height),
                width: Dimension::Dp(width),
                // Centred and as wide as its tabs, not stretched over a wide window.
                align_self: Some(Align::Center),
                shrink: 0.0,
                ..LayoutStyle::default()
            }
        } else {
            LayoutStyle {
                direction: Direction::Column,
                padding: Edges {
                    bottom: inset,
                    ..Edges::ZERO
                },
                min_height: Dimension::Dp(style.height + inset),
                shrink: 0.0,
                ..LayoutStyle::default()
            }
        }
    });
    cx.bind_visual(root, move || {
        let theme = source.get();
        let bar = source.surface(&theme, MaterialRole::Bar);
        let bar = if theme.controls.tab_bar.label_in_pill {
            legible(bar, tab_color(&theme, false, true), theme.colors.hover)
        } else {
            bar
        };
        let radius = if floats(&theme) { RADIUS.full } else { 0.0 };
        bar.on(Visual::default().radii([radius; 4]), bar.border())
    });
}

/// The line on top of an attached bar: the look's separator width, none in a floating bar.
fn separator_line(cx: &mut BuildCx, source: ThemeSource) -> ElementId {
    let line = cx.element();
    cx.bind_semantics(line, hidden);
    cx.bind_layout(line, move || {
        let theme = source.get();
        LayoutStyle {
            height: Dimension::Dp(if floats(&theme) {
                0.0
            } else {
                theme.controls.separator_width
            }),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(line, move || {
        Visual::default().background(source.get().colors.separator)
    });
    line
}

/// The row of tabs: spread over the bar, from its top in an attached bar, centred in a floating
/// one.
fn bind_row(cx: &mut BuildCx, row: ElementId, source: ThemeSource) {
    cx.bind_layout(row, move || {
        let theme = source.get();
        let style = theme.controls.tab_bar;
        let in_pill = style.label_in_pill;
        LayoutStyle {
            direction: Direction::Row,
            align_items: if in_pill { Align::Center } else { Align::Start },
            justify: Justify::SpaceAround,
            padding: Edges {
                top: if in_pill { 0.0 } else { ATTACHED_TOP_DP },
                ..Edges::ZERO
            },
            grow: 1.0,
            ..LayoutStyle::default()
        }
    });
}

/// The colour of a tab's icon and label: the chosen one's accent, the others' rest colour.
fn tab_color(theme: &Theme, chosen: bool, label: bool) -> Rgba {
    let style = theme.controls.tab_bar;
    let role = match (chosen, label) {
        (true, true) if !style.label_in_pill => ColorRole::OnSurface,
        (true, _) => ColorRole::Primary,
        (false, _) if style.label_in_pill => ColorRole::OnSurface,
        (false, _) => ColorRole::OnSurfaceMuted,
    };
    theme.colors.get(role)
}

/// The fill of the chosen tab's pill, and while it is `pressed`. A pill that holds the label is
/// opaque, the look's pill colour as it is on a card: the accent on it reads the same whatever lies
/// under the bar. A press shows the card's own colour, a step away from the accent. A pill under the
/// icon alone lies on a solid bar, and a press shows the strong tint.
fn chosen_fill(theme: &Theme, pressed: bool) -> Rgba {
    let style = theme.controls.tab_bar;
    let pill = theme.colors.get(style.pill_role);
    match (style.label_in_pill, pressed) {
        (true, false) => over(pill, Some(theme.colors.surface)),
        (true, true) => theme.colors.surface,
        (false, false) => pill,
        (false, true) => theme.colors.accent_tint_strong,
    }
}

/// One tab: a tab element holding its pill (the icon, and the label in a bar that puts it there) and
/// the label below the pill otherwise.
fn build_tab(
    cx: &mut BuildCx,
    shared: &Rc<Shared>,
    source: ThemeSource,
    index: usize,
) -> ElementId {
    let tab = shared.tabs[index].clone();
    let selected = shared.selected;
    let chosen: Memo<bool> = memo(move || selected.get() == index);
    let (pressed, hover) = (signal(false), Hover::new());
    let root = cx.element();
    let pill = cx.element();
    let mut inside = Vec::with_capacity(1);
    if let Some(icon) = tab.icon {
        let size = source.get().controls.tab_bar.icon_size;
        let glyph = cx.icon(icon, size, move || {
            tab_color(&source.get(), chosen.get(), false)
        });
        cx.bind_semantics(glyph, hidden);
        inside.push(glyph);
    }
    let text = tab_label(cx, &tab.label, source, chosen);
    cx.set_children(pill, &inside);
    cx.set_children(root, &[pill, text]);
    bind_tab_layout(cx, root, pill, source);
    bind_tab_look(cx, root, pill, source, chosen, pressed, hover);
    let held = held_by_dialog(cx, root);
    cx.on_press_change(root, move |down| pressed.set(down && !held()));
    hover.follow_while(cx, root, move || !chosen.get());
    let label = Rc::clone(&tab.label);
    let open = Rc::clone(shared);
    let held = held_by_dialog(cx, root);
    cx.on_tap(root, move || {
        if held() {
            return;
        }
        open.selected.set(index);
        if let Some(on_open) = open.on_open.borrow_mut().as_mut() {
            on_open(index);
        }
    });
    cx.bind_semantics(root, move || Semantics {
        role: Role::Tab,
        label: Some(label()),
        selected: Some(chosen.get()),
        position: Some(index),
        ..Semantics::default()
    });
    cx.bind_semantics(text, hidden);
    root
}

/// The label: one line at the bar's label size and weight, in the label type's line height, in
/// the colour of its tab.
fn tab_label(
    cx: &mut BuildCx,
    label: &Reader,
    source: ThemeSource,
    chosen: Memo<bool>,
) -> ElementId {
    let read = Rc::clone(label);
    cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let style = theme.controls.tab_bar;
            let line = theme.type_scale.get(TypeRole::Label).line_height;
            let text = TextStyle::new(style.label_size)
                .with_line_height(line)
                .with_weight(style.label_weight)
                .with_max_lines(Some(1));
            (text, tab_color(&theme, chosen.get(), true))
        },
    )
}

/// A tab's layout: a column that takes an equal share of the row, or is as wide as its label
/// needs and at least the look's item width, so a large font scale never cuts a label. In a
/// bar whose pill holds the label the tab is the pill's height and the icon and label sit in it;
/// otherwise the pill is the icon's own box of the look's size, and the label hangs under it. Both
/// forms are the same elements, so a look change lays them out again and rebuilds nothing.
fn bind_tab_layout(cx: &mut BuildCx, root: ElementId, pill: ElementId, source: ThemeSource) {
    cx.bind_layout(root, move || {
        let style = source.get().controls.tab_bar;
        let (min_width, grow) = if style.item_width > 0.0 {
            (style.item_width, 0.0)
        } else {
            (0.0, 1.0)
        };
        LayoutStyle {
            direction: Direction::Column,
            align_items: Align::Center,
            justify: Justify::Center,
            gap: if style.label_in_pill {
                IN_PILL_GAP_DP
            } else {
                LABEL_GAP_DP
            },
            grow,
            basis: if grow > 0.0 {
                Dimension::Dp(0.0)
            } else {
                Dimension::Auto
            },
            min_width: Dimension::Dp(min_width),
            min_height: Dimension::Dp(if style.label_in_pill {
                style.pill_height
            } else {
                0.0
            }),
            ..LayoutStyle::default()
        }
    });
    cx.bind_layout(pill, move || {
        let style = source.get().controls.tab_bar;
        LayoutStyle {
            align_items: Align::Center,
            justify: Justify::Center,
            width: if style.pill_width > 0.0 && !style.label_in_pill {
                Dimension::Dp(style.pill_width)
            } else {
                Dimension::Auto
            },
            min_height: Dimension::Dp(if style.label_in_pill {
                0.0
            } else {
                style.pill_height
            }),
            ..LayoutStyle::default()
        }
    });
}

/// A tab's look: the fill of the chosen tab's pill ([`chosen_fill`]; the strong tint while a finger
/// is on another tab) on the icon's box, or on the whole tab where the pill holds the label, the
/// same shape in `Hover` under the pointer for a tab that is not chosen, and the focus ring around
/// the tab, its gap in the bar's colour.
fn bind_tab_look(
    cx: &mut BuildCx,
    root: ElementId,
    pill: ElementId,
    source: ThemeSource,
    chosen: Memo<bool>,
    pressed: Signal<bool>,
    hover: Hover,
) {
    let fill = move |theme: &Theme| {
        let hover = hover.strength(!chosen.get());
        if chosen.get() {
            Some(chosen_fill(theme, pressed.get()))
        } else if pressed.get() {
            Some(theme.colors.accent_tint_strong)
        } else {
            blended(None, theme.colors.hover, hover)
        }
    };
    cx.bind_visual(pill, move || {
        let theme = source.get();
        let style = theme.controls.tab_bar;
        Visual::default()
            .background(fill(&theme).filter(|_| !style.label_in_pill))
            .radii([style.pill_height / 2.0; 4])
    });
    cx.bind_visual(root, move || {
        let theme = source.get();
        let style = theme.controls.tab_bar;
        let visual = Visual::default()
            .background(fill(&theme).filter(|_| style.label_in_pill))
            .radii([style.pill_height / 2.0; 4]);
        let bar = theme.materials.get(MaterialRole::Bar).fill(&theme.colors);
        focus_ring(visual, &theme, bar)
    });
}
