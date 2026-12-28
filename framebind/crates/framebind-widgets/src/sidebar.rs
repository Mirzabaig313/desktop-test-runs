//! The sidebar of a wide window: a pane of rows beside the content. In a narrow window the pane is
//! hidden and can be shown over the content.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Align, Axis, BuildCx, Density, Dimension, Direction, Edges, ElementId, IconData, Justify, Key,
    LayoutStyle, Memo, Modifiers, Offsets, Position, Rgba, Role, Semantics, Signal, View, Visual,
    WindowSize, effect, memo, on_cleanup, signal, untrack,
};

use crate::containers::{fill_parent, hidden};
use crate::dialog::{build_back, give_focus_back};
use crate::focus_ring::hugging_focus_ring;
use crate::hover::{Hover, blended};
use crate::icon::square;
use crate::look::{ThemeSource, theme_source};
use crate::material::{MaterialRole, Surface};
use crate::overlay_warnings::held_by_dialog;
use crate::scroll::scroll_view_over;
use crate::theme::{ColorRole, SPACE, Theme, TypeRole, faded};
use crate::{IconButton, Level, SidebarStyle, TextValue, icon_button, icons};

/// The narrowest window, in dp, that shows a [`sidebar`]'s pane beside its content.
pub const MIN_WIDTH_WITH_SIDEBAR_DP: f32 = 640.0;

/// In dp. A row draws it as tall as a line of its label.
const ICON_DP: f32 = 20.0;

type Reader = Rc<dyn Fn() -> String>;
type OpenHandler = Box<dyn FnMut(usize)>;

/// Whether the window has room for a [`sidebar`]: [`Density::Compact`] and at least
/// [`MIN_WIDTH_WITH_SIDEBAR_DP`] wide.
///
/// A sidebar hides its own pane in a narrow window, so build the same tree at every width. Use this
/// for what else depends on the room. It reads false while the app's root is first built, as the
/// window has no size yet.
pub fn sidebar_fits(cx: &mut BuildCx) -> Memo<bool> {
    let (density, window) = (cx.env().density, cx.env().window_size);
    memo(move || density.get() == Density::Compact && has_room(window.get()))
}

/// Whether the pane fits beside the content.
fn has_room(window: WindowSize) -> bool {
    window.width >= MIN_WIDTH_WITH_SIDEBAR_DP
}

/// Whether a [`sidebar`]'s pane shows, with a call to hide and show it. Pass the same one to
/// [`sidebar`] and to its [`sidebar_button`]. Each sidebar needs its own, which debug builds check.
///
/// In a window of [`MIN_WIDTH_WITH_SIDEBAR_DP`] or wider the app's signal decides. The app may
/// store it, as a narrow window never writes it. In a narrower window the pane is hidden, and
/// [`SidebarPane::toggle`] shows it over the content until the window gets wide again. Nothing is
/// rebuilt, so the content keeps its state.
#[derive(Clone, Copy, Debug)]
pub struct SidebarPane {
    wanted: Signal<bool>,
    fits: Memo<bool>,
    over: Signal<bool>,
    place: Memo<Place>,
    /// Whether the pane lies over the content.
    covers: Memo<bool>,
    /// Whether a live sidebar has this handle.
    bound: Signal<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Beside,
    Over,
    Hidden,
}

impl SidebarPane {
    /// The pane shows beside the content while `wanted` is true and the window has room.
    pub fn new(cx: &mut BuildCx, wanted: Signal<bool>) -> Self {
        let window = cx.env().window_size;
        let (fits, over) = (memo(move || has_room(window.get())), signal(false));
        let covers = memo(move || !fits.get() && over.get());
        let place = memo(move || {
            if covers.get() {
                Place::Over
            } else if fits.get() && wanted.get() {
                Place::Beside
            } else {
                Place::Hidden
            }
        });
        let pane = SidebarPane {
            wanted,
            fits,
            over,
            place,
            covers,
            bound: signal(false),
        };
        effect(move || {
            fits.get();
            pane.close();
        });
        pane
    }

    /// Whether the pane shows, beside the content or over it. Tracked.
    pub fn is_shown(self) -> bool {
        self.place.get() != Place::Hidden
    }

    /// Hides or shows the pane: beside the content if the window has room, where it writes the
    /// app's signal, and otherwise over it.
    pub fn toggle(self) {
        let shows = if self.fits.get_untracked() {
            self.wanted
        } else {
            self.over
        };
        shows.set(!shows.get_untracked());
    }

    /// Claims the handle for the sidebar being built.
    fn bind(self) {
        debug_assert!(
            !self.bound.get_untracked(),
            "a SidebarPane is for one sidebar: make one for each"
        );
        self.bound.set(true);
        on_cleanup(move || {
            // `None` when the handle's own scope is gone.
            let _ = self.bound.try_set(false);
        });
    }

    /// Hides a pane that lies over the content.
    fn close(self) {
        if self.over.get_untracked() {
            self.over.set(false);
        }
    }
}

/// An icon button that hides and shows a [`sidebar`]'s pane. Put it in the bar of the page beside
/// the pane. Screen readers read it as pressed while the pane shows. It does nothing while a dialog
/// of the page shows.
///
/// A debug build panics on a tap if no sidebar has `pane`.
pub fn sidebar_button(label: impl Into<TextValue>, pane: SidebarPane) -> IconButton {
    icon_button(icons::PANEL_LEFT, label)
        .of_window()
        .toggled(move || pane.is_shown())
        .on_tap(move || {
            debug_assert!(
                pane.bound.get_untracked(),
                "sidebar_button has a SidebarPane that no sidebar has"
            );
            pane.toggle();
        })
}

/// The settings of a row: see [`Sidebar::row`].
#[must_use]
pub struct SidebarRow {
    icon: Option<IconData>,
}

impl SidebarRow {
    /// The icon before the label.
    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }
}

struct Row {
    label: Reader,
    icon: Option<IconData>,
}

/// A sidebar and its content: see [`sidebar`].
#[must_use]
pub struct Sidebar {
    title: Reader,
    selected: Signal<usize>,
    content: Box<dyn View>,
    rows: Vec<Row>,
    on_open: Option<OpenHandler>,
    pane: SidebarPane,
    button: TextValue,
}

/// A window with a pane of rows under `title`, and `content` beside it. Add rows with
/// [`Sidebar::row`]. `selected` is the index of the selected row, and the app shows the content for
/// it. Give the sidebar the window's whole height, inside the safe area.
///
/// A tap, a screen reader's click, Enter or Space on a row writes its index to `selected` and calls
/// [`Sidebar::on_open`]. Rows do nothing while a dialog of the content shows.
///
/// In a window narrower than [`MIN_WIDTH_WITH_SIDEBAR_DP`] the pane is hidden, and its
/// [`SidebarPane`] shows it over the content. A row, a click outside, Back, Escape and the button
/// in the pane's header, named `button`, close it again, and the focus goes back to where it was.
/// Control, Meta and S together toggle the pane at every width.
///
/// The rows are one Tab stop, entered at the selected row. The arrow keys move the focus between
/// them without opening one. Screen readers get a list with the name `title`, and each row with its
/// position and whether it is selected. Over the content the pane is modal.
///
/// The look's [`SidebarStyle`] sets the sizes. A raised panel draws its line over the content but
/// does not cut the content to its round corners.
///
/// ```
/// use framebind_core::{BuildCx, ElementId, View, signal};
/// use framebind_widgets::{SidebarPane, icons, sidebar, text};
///
/// fn app() -> impl View {
///     |cx: &mut BuildCx| -> ElementId {
///         let wanted = signal(true);
///         let selected = signal(0_usize);
///         let pane = SidebarPane::new(cx, wanted);
///         sidebar("Notes", selected, pane, "Hide the sidebar", text("The chosen folder"))
///             .row("All notes", |r| r.icon(icons::FILE_TEXT))
///             .row("Archive", |r| r.icon(icons::FOLDER))
///             .build(cx)
///     }
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn sidebar(
    title: impl Into<TextValue>,
    selected: Signal<usize>,
    pane: SidebarPane,
    button: impl Into<TextValue>,
    content: impl View + 'static,
) -> Sidebar {
    Sidebar {
        title: title.into().into_reader(),
        selected,
        content: Box::new(content),
        rows: Vec::new(),
        on_open: None,
        pane,
        button: button.into(),
    }
}

impl Sidebar {
    /// Adds a row. `row` gets a new [`SidebarRow`] and returns it with its settings: `|r|
    /// r.icon(icons::HOUSE)`, or `|r| r` for none.
    pub fn row(
        mut self,
        label: impl Into<TextValue>,
        row: impl FnOnce(SidebarRow) -> SidebarRow,
    ) -> Self {
        let SidebarRow { icon } = row(SidebarRow { icon: None });
        self.rows.push(Row {
            label: label.into().into_reader(),
            icon,
        });
        self
    }

    /// Called with the index of an opened row, after `selected` is written. Also called for the row
    /// that is already selected, so a page can go back to its first screen.
    pub fn on_open(mut self, f: impl FnMut(usize) + 'static) -> Self {
        self.on_open = Some(Box::new(f));
        self
    }
}

struct Shared {
    source: ThemeSource,
    selected: Signal<usize>,
    on_open: RefCell<Option<OpenHandler>>,
    pane: SidebarPane,
    rows: RefCell<Vec<ElementId>>,
    /// The focused element while it is in the pane.
    focused: Signal<Option<ElementId>>,
}

impl Shared {
    fn style(&self) -> SidebarStyle {
        self.source.get().controls.sidebar
    }
}

impl View for Sidebar {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Sidebar {
            title,
            selected,
            content,
            rows,
            on_open,
            pane,
            button,
        } = self;
        pane.bind();
        let pane_root = cx.element();
        let focused = focus_inside(cx, pane_root);
        let shared = Rc::new(Shared {
            source: theme_source(cx),
            selected,
            on_open: RefCell::new(on_open),
            pane,
            rows: RefCell::default(),
            focused,
        });
        let root = cx.element();
        let outside = outside(cx, pane);
        let slot = pane_slot(cx, &shared, pane_root, (title, button, rows));
        let panel = panel(cx, &shared, content);
        cx.set_children(root, &[outside, slot, panel]);
        cx.bind_layout(root, || LayoutStyle {
            direction: Direction::Row,
            grow: 1.0,
            ..LayoutStyle::default()
        });
        let source = shared.source;
        cx.bind_visual(root, move || {
            let theme = source.get();
            let ground = theme.controls.sidebar.ground();
            Visual::default().background(theme.colors.get(ground))
        });
        // On the root, which is painted while the pane is hidden.
        bind_key(cx, root, pane);
        root
    }
}

fn bind_key(cx: &mut BuildCx, e: ElementId, pane: SidebarPane) {
    let keys = Modifiers {
        ctrl: true,
        meta: true,
        ..Modifiers::default()
    };
    cx.on_shortcut(e, Key::Char('s'), keys, move || pane.toggle());
}

/// Covers the content while the pane lies over it. A tap closes the pane.
fn outside(cx: &mut BuildCx, pane: SidebarPane) -> ElementId {
    let outside = cx.element();
    cx.bind_layout(outside, fill_parent);
    cx.set_on_top(outside, true);
    cx.bind_pass_through(outside, move || !pane.covers.get());
    cx.on_tap(outside, move || pane.close());
    // A drag or a wheel must not scroll what is under it.
    cx.on_pan(outside, Axis::Both, |_| {});
    cx.bind_semantics(outside, hidden);
    outside
}

/// The focused element while it is inside `e`. With a memo in place of the signal, every row would
/// check again on each move of the focus.
fn focus_inside(cx: &BuildCx, e: ElementId) -> Signal<Option<ElementId>> {
    let (focus, inside) = (cx.env().focus, cx.within(e));
    let focused = signal(None);
    effect(move || {
        let now = focus.get().filter(|&at| inside(at));
        if focused.get_untracked() != now {
            focused.set(now);
        }
    });
    focused
}

/// The slot that holds the pane. While the pane is hidden the slot has no width and clips all of
/// it. Nothing inside is laid out again, and what is clipped away takes no touch and no focus and
/// has no accessibility node.
fn pane_slot(
    cx: &mut BuildCx,
    shared: &Rc<Shared>,
    pane: ElementId,
    parts: (Reader, TextValue, Vec<Row>),
) -> ElementId {
    let slot = cx.element();
    // Before the pane's own bindings, so that the focus goes back while its old holder is still in
    // the pane.
    bind_place(cx, shared, slot, pane);
    build_pane(cx, shared, pane, parts);
    let place = Rc::clone(shared);
    cx.bind_layout(slot, move || {
        let style = place.style();
        let inset = style.pane_inset;
        let slot = LayoutStyle {
            direction: Direction::Row,
            width: Dimension::Dp(style.width),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        match place.pane.place.get() {
            Place::Beside => LayoutStyle {
                margin: Edges::all(inset),
                ..slot
            },
            Place::Over => LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    top: Some(inset),
                    bottom: Some(inset),
                    start: Some(inset),
                    end: None,
                },
                ..slot
            },
            Place::Hidden => LayoutStyle {
                width: Dimension::Dp(0.0),
                margin: Edges {
                    top: inset,
                    bottom: inset,
                    ..Edges::ZERO
                },
                ..slot
            },
        }
    });
    let shown = shared.pane;
    cx.bind_visual(slot, move || Visual::default().clip(!shown.is_shown()));
    slot
}

/// Shows the pane over the content, moves the focus into it and binds Back. The Back handler is
/// made anew each time, as the last one made is the one that runs.
fn bind_place(cx: &mut BuildCx, shared: &Rc<Shared>, slot: ElementId, pane: ElementId) {
    let (shared, focus) = (Rc::clone(shared), cx.env().focus);
    let (shown, selected) = (shared.pane, shared.selected);
    let in_pane = cx.within(pane);
    let mut before: Option<ElementId> = None;
    let mut covered = false;
    cx.bind_children(slot, move |cx| {
        let covers = shown.covers.get();
        if covers != std::mem::replace(&mut covered, covers) {
            cx.set_on_top(slot, covers);
            untrack(|| match shown.place.get() {
                Place::Over => {
                    before = focus.get_untracked();
                    let rows = shared.rows.borrow();
                    let at = rows.get(selected.get_untracked()).or(rows.first());
                    focus.set(at.copied());
                }
                Place::Hidden => give_focus_back(cx, focus, &mut before, &in_pane),
                // The window has room again, and the pane still shows.
                Place::Beside => before = None,
            });
        }
        if covers {
            vec![pane, build_back(cx, shown.over, true)]
        } else {
            vec![pane]
        }
    });
}

/// The pane: the title over the rows. Over the content it is modal.
fn build_pane(
    cx: &mut BuildCx,
    shared: &Rc<Shared>,
    pane: ElementId,
    (title, button, rows): (Reader, TextValue, Vec<Row>),
) {
    let (source, shown) = (shared.source, shared.pane);
    let header = header(cx, shared, &title, button);
    let (count, built) = (rows.len(), Rc::clone(shared));
    let name = Rc::clone(&title);
    let list = scroll_view_over(
        move |cx, _viewport, _shown| vec![row_stack(cx, &built, rows)],
        move || Semantics {
            role: Role::List,
            // Over the content the pane has the name.
            label: (!shown.covers.get()).then(|| title()),
            set_size: Some(count),
            ..Semantics::default()
        },
    )
    .build(cx);
    cx.set_children(pane, &[header, list]);
    cx.set_focus_group(list, true);
    // The root's binding is behind the pane while it lies over the content.
    bind_key(cx, pane, shown);
    // For a platform that does not send Escape as Back.
    cx.on_key(pane, move |e| {
        let closes = e.key == Key::Escape && shown.covers.get_untracked();
        if closes {
            shown.close();
        }
        closes
    });
    cx.bind_semantics(pane, move || {
        let covers = shown.covers.get();
        Semantics {
            label: covers.then(|| name()),
            modal: covers,
            ..Semantics::default()
        }
    });
    cx.bind_layout(pane, move || LayoutStyle {
        direction: Direction::Column,
        width: Dimension::Dp(source.get().controls.sidebar.width),
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    cx.bind_visual(pane, move || {
        let theme = source.get();
        let surface = source.surface(&theme, MaterialRole::Sidebar);
        let radius = theme.controls.sidebar.pane_radius;
        if shown.covers.get() {
            let level = Level {
                radius,
                ..theme.levels.overlay
            };
            return level.visual(&theme.colors, surface);
        }
        surface.on(Visual::default().radii([radius; 4]), surface.border())
    });
}

/// The title, and over the content also the button that closes the pane. Both have the same height,
/// so the rows do not move.
fn header(cx: &mut BuildCx, shared: &Rc<Shared>, title: &Reader, button: TextValue) -> ElementId {
    let (source, shown) = (shared.source, shared.pane);
    let read = Rc::clone(title);
    let text = cx.text(
        move || read(),
        move || {
            let theme = source.get();
            (
                theme.type_scale.get(TypeRole::Caption).text_style(),
                theme.colors.on_chrome_muted,
            )
        },
    );
    // The list already has it as its name.
    cx.bind_semantics(text, hidden);
    let button = sidebar_button(button, shown).build(cx);
    let header = cx.element();
    cx.bind_children(header, move |_| {
        if shown.covers.get() {
            vec![text, button]
        } else {
            vec![text]
        }
    });
    cx.bind_layout(header, move || {
        let controls = source.get().controls;
        let side = controls.sidebar.row_inset + SPACE.s;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            justify: Justify::SpaceBetween,
            min_height: Dimension::Dp(SPACE.m + controls.control_height + SPACE.xs),
            shrink: 0.0,
            padding: Edges {
                top: SPACE.m,
                bottom: SPACE.xs,
                start: side,
                end: side,
            },
            ..LayoutStyle::default()
        }
    });
    header
}

fn row_stack(cx: &mut BuildCx, shared: &Rc<Shared>, rows: Vec<Row>) -> ElementId {
    let source = shared.source;
    let stack = cx.element();
    let slots: Vec<_> = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| build_row(cx, shared, index, row))
        .collect();
    cx.set_children(stack, &slots);
    cx.bind_layout(stack, move || {
        let side = source.get().controls.sidebar.row_inset;
        LayoutStyle {
            direction: Direction::Column,
            padding: Edges {
                top: SPACE.xs,
                bottom: SPACE.xs,
                start: side,
                end: side,
            },
            ..LayoutStyle::default()
        }
    });
    stack
}

/// `rest`, or the ink of the selected row.
fn ink(theme: &Theme, chosen: bool, rest: ColorRole) -> Rgba {
    let role = if chosen {
        ColorRole::OnSidebarSelected
    } else {
        rest
    };
    theme.colors.get(role)
}

/// A row in a slot that draws its fill and clips it. Rows touch each other, so the focus ring is
/// drawn inside the row's edge.
fn build_row(cx: &mut BuildCx, shared: &Rc<Shared>, index: usize, row: Row) -> ElementId {
    let Row { label, icon } = row;
    let (source, selected) = (shared.source, shared.selected);
    let chosen = memo(move || selected.get() == index);
    let (slot, root) = (cx.element(), cx.element());
    cx.set_children(slot, &[root]);
    let mut parts = Vec::with_capacity(2);
    if let Some(icon) = icon {
        parts.push(row_icon(cx, source, chosen, icon));
    }
    parts.push(row_label(cx, source, chosen, &label));
    cx.set_children(root, &parts);
    cx.bind_layout(root, move || {
        let controls = source.get().controls;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            gap: SPACE.s,
            padding: Edges {
                top: SPACE.xs,
                bottom: SPACE.xs,
                start: SPACE.s,
                end: SPACE.s,
            },
            min_height: Dimension::Dp(controls.sidebar.row_height.max(controls.min_target)),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    let (pressed, hover) = (signal(false), Hover::new());
    let focused = shared.focused;
    let state = memo(move || match (chosen.get(), focused.get() == Some(root)) {
        (true, _) => RowState::Chosen,
        (_, true) => RowState::Focused,
        _ => RowState::Plain,
    });
    let lit = move || state.get() == RowState::Plain;
    cx.bind_visual(slot, move || {
        row_visual(&source.get(), state.get(), pressed.get(), hover).clip(true)
    });
    cx.bind_visual(root, move || row_ring(&source.get(), chosen.get()));
    let held = held_by_dialog(cx, root);
    cx.on_press_change(root, move |down| pressed.set(down && !held()));
    hover.follow_while(cx, root, lit);
    let (open, held) = (Rc::clone(shared), held_by_dialog(cx, root));
    cx.on_tap(root, move || {
        if held() {
            return;
        }
        open.selected.set(index);
        if let Some(on_open) = open.on_open.borrow_mut().as_mut() {
            on_open(index);
        }
        open.pane.close();
    });
    shared.rows.borrow_mut().push(root);
    cx.bind_semantics(root, move || Semantics {
        role: Role::ListItem,
        label: Some(label()),
        selected: Some(chosen.get()),
        position: Some(index),
        ..Semantics::default()
    });
    slot
}

#[derive(Clone, Copy, PartialEq)]
enum RowState {
    Chosen,
    /// Reached with the keys. It shows no hover fill, which would lie under the ring.
    Focused,
    Plain,
}

/// The selected row keeps its fill under the pointer and while it is pressed.
fn row_visual(theme: &Theme, state: RowState, pressed: bool, hover: Hover) -> Visual {
    let (style, colors) = (theme.controls.sidebar, theme.colors);
    let visual = if state == RowState::Chosen {
        let lift = if style.selected_lift {
            theme.levels.lift
        } else {
            Level::new(0.0)
        };
        lift.visual(&colors, Surface::fill(Some(colors.sidebar_selected)))
    } else if pressed {
        Visual::default().background(colors.fill_pressed)
    } else {
        let (role, share) = style.hover;
        let lit = faded(colors.get(role), share);
        Visual::default().background(blended(None, lit, hover.strength(state == RowState::Plain)))
    };
    visual.radii([style.row_radius; 4])
}

/// The focus ring. On the selected row it has the label's colour, because the row's fill can be the
/// accent. A look that draws no ring gets none here.
fn row_ring(theme: &Theme, chosen: bool) -> Visual {
    let style = theme.controls.sidebar;
    let role = if theme.colors.focus.3 == 0 {
        ColorRole::Focus
    } else if chosen {
        ColorRole::OnSidebarSelected
    } else {
        style.focus_role
    };
    hugging_focus_ring(Visual::default().radii([style.row_radius; 4]), theme)
        .focus_ring(theme.colors.get(role))
}

fn row_icon(
    cx: &mut BuildCx,
    source: ThemeSource,
    chosen: Memo<bool>,
    icon: IconData,
) -> ElementId {
    let font_scale = cx.env().font_scale;
    let glyph = cx.icon(icon, ICON_DP, move || {
        ink(&source.get(), chosen.get(), ColorRole::SidebarIcon)
    });
    cx.bind_layout(glyph, move || {
        let line = source.get().type_scale.get(TypeRole::Label).line_dp();
        square(line * font_scale.get())
    });
    cx.bind_semantics(glyph, hidden);
    glyph
}

fn row_label(
    cx: &mut BuildCx,
    source: ThemeSource,
    chosen: Memo<bool>,
    label: &Reader,
) -> ElementId {
    let read = Rc::clone(label);
    let text = cx.text(
        move || read(),
        move || {
            let theme = source.get();
            (
                theme.type_scale.get(TypeRole::Label).text_style(),
                ink(&theme, chosen.get(), ColorRole::OnChrome),
            )
        },
    );
    cx.bind_semantics(text, hidden);
    text
}

/// The content's panel. Its line is a box over the content, or a page with square corners would
/// cover the line's round ones. The panel clips the content, so a page that slides stays out of the
/// pane.
fn panel(cx: &mut BuildCx, shared: &Rc<Shared>, content: Box<dyn View>) -> ElementId {
    let source = shared.source;
    let panel = cx.element();
    let (content, edge) = (content.build(cx), card_edge(cx, source));
    cx.set_children(panel, &[content, edge]);
    let place = Rc::clone(shared);
    cx.bind_layout(panel, move || {
        let theme = source.get();
        let style = theme.controls.sidebar;
        let (inset, line) = if style.is_raised() {
            let line = card(source, &theme).1.map_or(0.0, |(width, _)| width);
            (style.content_inset, line)
        } else {
            (0.0, 0.0)
        };
        LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            basis: Dimension::Dp(0.0),
            min_width: Dimension::Dp(0.0),
            margin: Edges {
                start: if place.pane.place.get() == Place::Beside {
                    0.0
                } else {
                    inset
                },
                top: inset,
                end: inset,
                bottom: inset,
            },
            padding: Edges::all(line),
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(panel, move || {
        let theme = source.get();
        let visual = if theme.controls.sidebar.is_raised() {
            card(source, &theme).0
        } else {
            Visual::default()
        };
        visual.clip(true)
    });
    panel
}

fn card_edge(cx: &mut BuildCx, source: ThemeSource) -> ElementId {
    let edge = cx.element();
    cx.bind_layout(edge, fill_parent);
    cx.bind_visual(edge, move || {
        let theme = source.get();
        let style = theme.controls.sidebar;
        let line = card(source, &theme).1.filter(|_| style.is_raised());
        Visual::default()
            .border(line)
            .radii([style.content_radius; 4])
    });
    cx.set_pass_through(edge, true);
    cx.bind_semantics(edge, hidden);
    edge
}

fn card(source: ThemeSource, theme: &Theme) -> (Visual, Option<(f32, Rgba)>) {
    let surface = source.surface(theme, MaterialRole::Card);
    let level = Level {
        radius: theme.controls.sidebar.content_radius,
        ..theme.levels.card
    };
    let line = level.edge(&theme.colors, surface.border());
    (surface.on(level.shape(), None), line)
}
