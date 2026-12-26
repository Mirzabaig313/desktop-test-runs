//! The tab form, which every window but a `Compact` one shows, and the navigation state it shares with
//! the sidebar form (`sidebar_form`).
//!
//! The tab form is the bottom tab bar, and above it one keyed child per tab, each a navigator of
//! its own whose root is the tab's page. A floating bar (the Glass look's capsule) lies over the
//! page instead, and the pages scroll under it (`dock`, `bars_inset`). One navigator is alive at a time (nested navigators are not
//! supported), so a tab switch drops the pages pushed on the tab left. A page opened from a row is
//! pushed on the shown tab's navigator and the bar stays.
//!
//! [`Navigation`] holds what the two forms and every page share: the row the sidebar selects, the
//! tab, the layout, which form the app shows and whether the sidebar's pane shows. The form follows
//! the density, which a host sets when it starts, so a window's size never changes it. The bar hides
//! while the soft keyboard is up (`Env::keyboard_inset` above 0), whatever has the focus.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BackEvent, BuildCx, Density, Dimension, Direction, Edges, ElementId, IconData, LayoutStyle,
    Memo, Offsets, Position, Semantics, Signal, View, effect, memo, signal,
};
use framebind_widgets::{
    ContentInset, Navigator, SidebarPane, bars_inset, icons, navigator, tab_bar, theme_source,
};

use crate::{Gallery, Layout, Page, counted_home, fields, home, lab, pages};

#[cfg(test)]
use crate::PROBE;

/// The tabs of the bottom bar, in the order the bar shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Home,
    Pages,
    Fields,
    Lab,
}

impl Tab {
    pub(crate) const ALL: [Tab; 4] = [Tab::Home, Tab::Pages, Tab::Fields, Tab::Lab];

    /// The tab's place in [`Tab::ALL`], the value the bar's `Signal<usize>` holds.
    pub(crate) fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    /// The tab at `index`; an index past the end gives the first tab.
    pub(crate) fn from_index(index: usize) -> Tab {
        Tab::ALL.get(index).copied().unwrap_or(Tab::Home)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Pages => "Pages",
            Tab::Fields => "Fields",
            Tab::Lab => "Lab",
        }
    }

    fn icon(self) -> IconData {
        match self {
            Tab::Home => icons::HOUSE,
            Tab::Pages => icons::LAYOUT_GRID,
            Tab::Fields => icons::TEXT_CURSOR_INPUT,
            Tab::Lab => icons::FLASK_CONICAL,
        }
    }
}

/// What the shell and every page share, made once beside the gallery's other state so it outlives
/// each build of the shell. `Copy`; UI thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Navigation {
    /// The sidebar's selected row: 0 is the home screen, and a page is its place in [`Page::ALL`]
    /// plus 1.
    pub(crate) selected: Signal<usize>,
    /// The shown tab's place in [`Tab::ALL`]: the signal the tab bar chooses with.
    tab: Signal<usize>,
    /// Which tree each page shows.
    pub(crate) layout: Signal<Layout>,
    /// Whether the app shows the sidebar form.
    pub(crate) has_sidebar: Memo<bool>,
    /// The sidebar's pane, with the user's choice to show it, kept while the app runs.
    pub(crate) pane: SidebarPane,
    /// The page a gallery started on it pushes over the Pages tab's root, until that tab is
    /// first built.
    pushed_at_start: Signal<Option<Page>>,
}

impl Navigation {
    /// The state on the home screen, with `layout` as the layout.
    pub(crate) fn new(cx: &mut BuildCx, layout: Layout) -> Navigation {
        let density = cx.env().density;
        Navigation {
            selected: signal(0),
            tab: signal(Tab::Home.index()),
            layout: signal(layout),
            has_sidebar: memo(move || density.get() == Density::Compact),
            pane: SidebarPane::new(cx, signal(true)),
            pushed_at_start: signal(None),
        }
    }

    /// The tab shown, tracked. The tests read it.
    #[cfg(test)]
    pub(crate) fn tab(self) -> Tab {
        Tab::from_index(self.tab.get())
    }

    /// Shows `tab`. Its navigator is a new one, so the pages pushed on the tab left are dropped.
    pub(crate) fn show_tab(self, tab: Tab) {
        self.tab.set(tab.index());
    }

    /// Starts the gallery on `page`, before the shell is built: its row of the sidebar, and in the
    /// tab form the Fields or the Lab tab, or the page pushed over the Pages tab. The form is not
    /// known yet: the host sets the density after the first build.
    pub(crate) fn start_on(self, page: Page) {
        self.select(page);
        match page {
            Page::Fields => self.show_tab(Tab::Fields),
            Page::Lab => self.show_tab(Tab::Lab),
            _ => {
                self.show_tab(Tab::Pages);
                self.pushed_at_start.set(Some(page));
            }
        }
    }

    /// Selects the sidebar's row of `page`, which shows it.
    pub(crate) fn select(self, page: Page) {
        self.selected.set(page.index() + 1);
    }
}

impl Gallery {
    /// Whether the page being built is pushed over another, so its bar has a Back button. Read while
    /// the page is built.
    pub(crate) fn is_pushed(self) -> bool {
        self.nav.can_pop().get_untracked()
    }
}

/// The tab form, for a column that fills the window: the shown tab's page over the tab bar. The
/// bar hides while the soft keyboard is up; a field focused with no soft keyboard (a hardware one,
/// or the keyboard closed with Back) keeps it.
pub(crate) fn build(
    cx: &mut BuildCx,
    state: impl Fn(Navigator) -> Gallery + Copy + 'static,
    navigation: Navigation,
) -> Vec<ElementId> {
    let env = cx.env();
    let (keyboard_inset, safe_area) = (env.keyboard_inset, env.safe_area);
    // A memo, so a keyboard that changes its height reruns neither the bar nor the padding.
    let keyboard_up = memo(move || keyboard_inset.get() > 0.0);
    let content = cx.element();
    cx.bind_layout(content, move || {
        // The bar keeps the bottom edge clear itself; while it is hidden the page keeps it: the
        // safe area's bottom holds the keyboard then.
        let area = safe_area.get();
        LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            shrink: 1.0,
            basis: Dimension::Dp(0.0),
            padding: Edges {
                bottom: if keyboard_up.get() { area.bottom } else { 0.0 },
                ..area
            },
            ..LayoutStyle::default()
        }
    });
    let tab = navigation.tab;
    let shown: Shown = Rc::default();
    let building = Rc::clone(&shown);
    let inset = signal(ContentInset::ZERO);
    cx.bind_keyed_children(
        content,
        move || vec![tab.get()],
        move |cx, &index| {
            let tab = Tab::from_index(index);
            let building = Rc::clone(&building);
            // Every page's scroller under the bar takes its room (`under_bars`).
            bars_inset(inset, move || {
                move |cx: &mut BuildCx| build_tab(cx, state, navigation, &building, tab)
            })
            .build(cx)
        },
    );
    let mut bar = tab_bar(navigation.tab)
        .hidden(move || keyboard_up.get())
        .on_open(move |index| pop_chosen_tab(&shown, index));
    for tab in Tab::ALL {
        bar = bar.tab(tab.label(), move |t| t.icon(tab.icon()));
    }
    let bar = bar.build(cx);
    vec![content, dock(cx, bar, inset)]
}

/// The bar's dock. A floating bar (the look's `side_inset` above 0: the Glass look) lies over the
/// page, at the bottom, and the pages scroll under it: `inset` holds the room it takes, its height
/// with its margins, or none while it is hidden. Only the capsule takes a touch: the dock lets one
/// beside it through to the page. An attached bar stays below the page, as before, and takes no
/// room from it.
fn dock(cx: &mut BuildCx, bar: ElementId, inset: Signal<ContentInset>) -> ElementId {
    let dock = cx.element();
    cx.set_children(dock, &[bar]);
    cx.set_pass_through(dock, true);
    let source = theme_source(cx);
    let floats = memo(move || source.get().controls.tab_bar.side_inset > 0.0);
    cx.bind_layout(dock, move || {
        if floats.get() {
            LayoutStyle {
                direction: Direction::Column,
                position: Position::Absolute,
                inset: Offsets {
                    start: Some(0.0),
                    end: Some(0.0),
                    bottom: Some(0.0),
                    top: None,
                },
                ..LayoutStyle::default()
            }
        } else {
            LayoutStyle {
                direction: Direction::Column,
                shrink: 0.0,
                ..LayoutStyle::default()
            }
        }
    });
    let frame = cx.frame_signal(dock);
    effect(move || {
        let room = if floats.get() { frame.get().h } else { 0.0 };
        let now = ContentInset::new(0.0, room);
        if inset.get_untracked() != now {
            inset.set(now);
        }
    });
    dock
}

/// The shown tab and its navigator, written when the tab is built: the bar's open event needs
/// the navigator of the tab that is chosen now.
type Shown = Rc<Cell<Option<(Tab, Navigator)>>>;

/// A tap on the tab at `index` of the bar, after the bar chose it: when it is the tab already
/// shown, its pushed page pops, so the tab is at its root again (the navigator's own transition,
/// full or reduced). At the root, and on a tab that was not shown, nothing happens. The gallery
/// pushes one page deep; the loop would also take a deeper stack to the root.
fn pop_chosen_tab(shown: &Shown, index: usize) {
    if let Some((tab, nav)) = shown.get()
        && tab == Tab::from_index(index)
    {
        while nav.pop() {}
    }
}

/// One tab: a new navigator whose root is the tab's page, and the back handler of a tab root.
fn build_tab(
    cx: &mut BuildCx,
    state: impl Fn(Navigator) -> Gallery + Copy + 'static,
    navigation: Navigation,
    shown: &Shown,
    tab: Tab,
) -> ElementId {
    let (nav, screens) = navigator(move |nav| root_page(state(nav), tab));
    shown.set(Some((tab, nav)));
    if tab == Tab::Pages
        && let Some(page) = navigation.pushed_at_start.get_untracked()
    {
        navigation.pushed_at_start.set(None);
        let g = state(nav);
        nav.push(move || page.pushed(g));
    }
    #[cfg(test)]
    PROBE.with(|p| p.set(Some(state(nav))));
    let holder = cx.element();
    cx.bind_layout(holder, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        ..LayoutStyle::default()
    });
    let screens = screens.build(cx);
    let catcher = root_back(cx, navigation, tab, nav.can_pop());
    cx.set_children(holder, &[screens, catcher]);
    holder
}

/// The page a tab opens on.
fn root_page(g: Gallery, tab: Tab) -> Box<dyn View> {
    match tab {
        Tab::Home => Box::new(counted_home(home::screen(g))),
        Tab::Pages => Box::new(pages::screen(g)),
        Tab::Fields => Box::new(fields::screen(g)),
        Tab::Lab => Box::new(lab::screen(g)),
    }
}

/// An element that takes system Back while a tab other than Home shows its root: the navigator's
/// own handler is not enabled there. It exists only then, and is built after the navigator, so it
/// is the handler the app uses; a pushed page removes it and the navigator's handler is the
/// active one again, predictive back included. Only the end of a gesture acts.
fn root_back(
    cx: &mut BuildCx,
    navigation: Navigation,
    tab: Tab,
    can_pop: Signal<bool>,
) -> ElementId {
    let slot = cx.element();
    cx.bind_layout(slot, || LayoutStyle {
        position: Position::Absolute,
        width: Dimension::Dp(0.0),
        height: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    cx.bind_semantics(slot, || Semantics {
        hidden: true,
        ..Semantics::default()
    });
    cx.bind_children(slot, move |cx| {
        if tab == Tab::Home || can_pop.get() {
            return Vec::new();
        }
        let handler = cx.element();
        cx.on_back(handler, signal(true), move |event| {
            if event == BackEvent::Invoked {
                navigation.show_tab(Tab::Home);
            }
            true
        });
        vec![handler]
    });
    slot
}
