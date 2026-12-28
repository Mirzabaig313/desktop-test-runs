//! The bottom tab bar.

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

/// The most tabs a [`tab_bar`] shows. It leaves out any past this number, as there is no room for
/// their labels.
pub const MAX_TABS: usize = 5;

/// The space above the items of an attached bar.
const ATTACHED_TOP_DP: f32 = 10.0;

/// Between a pill and the label below it.
const LABEL_GAP_DP: f32 = 4.0;

/// The width of a tab in a floating bar. It grows with the text size.
const FLOATING_TAB_DP: f32 = 90.0;

const MAX_FLOATING_BAR_DP: f32 = 480.0;

/// Between an icon and a label in the same pill.
const IN_PILL_GAP_DP: f32 = 2.0;

type Reader = Rc<dyn Fn() -> String>;
type OpenHandler = Box<dyn FnMut(usize)>;

/// The settings of a tab: see [`TabBar::tab`].
#[derive(Clone, Copy, Default)]
#[must_use]
pub struct TabItem {
    icon: Option<IconData>,
}

impl TabItem {
    /// The icon above the label.
    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }
}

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

/// A bottom tab bar. Add up to [`MAX_TABS`] tabs with [`TabBar::tab`]. `selected` is the index of
/// the chosen one.
///
/// A tap, a screen reader's click, Enter or Space on a tab writes its index to `selected` and calls
/// [`TabBar::on_open`].
///
/// The look's [`TabBarStyle`](crate::TabBarStyle) decides whether the bar is attached to the bottom
/// edge or floats as a capsule. It keeps clear of the bottom of the safe area, so put it outside
/// any box that pads for that. On glass the labels keep a contrast of 3:1 over any page, unless an
/// app's own label colour is a middle grey.
///
/// Screen readers get a tab list with the name "Tabs" ([`TabBar::label`]), and each tab with its
/// position and whether it is selected. The bar is one Tab stop, entered at the chosen tab, and the
/// arrow keys move between the tabs.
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
    /// Adds a tab. `tab` gets a new [`TabItem`] and returns it with its settings: `|t|
    /// t.icon(icons::HOUSE)`, or `|t| t` for none.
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

    /// Called with the index of an opened tab, after `selected` is written. Also called for the tab
    /// that is already chosen, so a page can go back to its first screen.
    pub fn on_open(mut self, f: impl FnMut(usize) + 'static) -> Self {
        self.on_open = Some(Box::new(f));
        self
    }

    /// The name of the bar for screen readers. "Tabs" by default.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Hides the bar while `f` reads true. It then takes no room and is not in the accessibility
    /// tree. Showing it builds it again.
    ///
    /// To hide it while the soft keyboard is up, check `Env::keyboard_inset` for a value above 0.
    /// The safe area's bottom also holds the system bars.
    pub fn hidden(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.hidden = Some(Box::new(f));
        self
    }
}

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
        // Holds the bar while it shows. While hidden it is an empty box that the layout does not
        // count.
        let hide = memo(hidden);
        let slot = cx.element();
        // The margin around a floating bar lets touches through.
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
                // A column, so that a floating bar can centre itself.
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

fn floats(theme: &Theme) -> bool {
    theme.controls.tab_bar.side_inset > 0.0
}

/// The separator line and the row of tabs, as one focus group.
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

/// The bar's box. Its glass is kept legible for the labels of the tabs that are not chosen. The
/// chosen one has its pill.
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
                // Not stretched over a wide window.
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

/// Only an attached bar has a line.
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

/// The fill of the chosen tab's pill. A pill that holds the label is opaque, so the label reads the
/// same over any page. While pressed it takes the card's colour, which contrasts with the accent.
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

/// A pill with the icon, and the label inside or below it.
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

/// The tab is at least as wide as its label, so a large font scale cuts nothing. A label "in the
/// pill" is not a child of it: the tab itself is then drawn as the pill. Both forms have the same
/// elements, so a new look rebuilds nothing.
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

/// The fill goes on the icon's box, or on the whole tab where the pill holds the label.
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
