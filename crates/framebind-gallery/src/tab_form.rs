//! The gallery with a bottom tab bar, for every window that is not `Compact`, and the navigation
//! state that it shares with `sidebar_form`.
//!
//! Each tab is a new navigator, since nested navigators are not supported. A tab switch drops the
//! pages pushed on the tab left. An attached bar sits below the page, and a floating one lies over
//! it ([`dock`]).

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BackEvent, BuildCx, Density, Dimension, Direction, Edges, ElementId, IconData, LayoutStyle,
    Memo, Offsets, Position, Signal, View, effect, memo, signal,
};
use framebind_widgets::{
    ContentInset, Navigator, SidebarPane, bars_inset, icons, navigator, tab_bar, theme_source,
};

use crate::{Gallery, Layout, Page, counted_home, fields, hide_from_readers, home, lab, pages};

#[cfg(test)]
use crate::PROBE;

/// In the order of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Home,
    Pages,
    Fields,
    Lab,
}

impl Tab {
    pub(crate) const ALL: [Tab; 4] = [Tab::Home, Tab::Pages, Tab::Fields, Tab::Lab];

    pub(crate) fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    /// The tab at `index`, or the first tab past the end.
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

/// What the shell and every page share. Made beside the gallery's other state, so it outlives each
/// build of the shell. UI thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Navigation {
    /// The sidebar's row: 0 is the home screen, and a page is its place in [`Page::ALL`] plus 1.
    pub(crate) selected: Signal<usize>,
    /// The shown tab's place in [`Tab::ALL`].
    tab: Signal<usize>,
    pub(crate) layout: Signal<Layout>,
    /// Whether the app shows the sidebar. It follows the density, not the window's size.
    pub(crate) has_sidebar: Memo<bool>,
    /// The sidebar's pane, with the user's choice to show it.
    pub(crate) pane: SidebarPane,
    /// The page to push over the Pages tab's root when that tab is first built.
    pushed_at_start: Signal<Option<Page>>,
}

impl Navigation {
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

    #[cfg(test)]
    pub(crate) fn tab(self) -> Tab {
        Tab::from_index(self.tab.get())
    }

    /// Shows `tab`, and drops the pages pushed on the one left.
    pub(crate) fn show_tab(self, tab: Tab) {
        self.tab.set(tab.index());
    }

    /// Starts the gallery on `page`. Sets both the sidebar's row and the tab, because the host sets
    /// the density only after the first build.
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

    pub(crate) fn select(self, page: Page) {
        self.selected.set(page.index() + 1);
    }
}

impl Gallery {
    /// Whether the page being built has one below it, and so a Back button. Not tracked.
    pub(crate) fn is_pushed(self) -> bool {
        self.nav.can_pop().get_untracked()
    }
}

/// The shown tab's page over the tab bar, which hides while the soft keyboard is up.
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
        // The bar keeps the bottom edge clear itself. While it is hidden, the safe area's bottom
        // holds the keyboard.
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
            // The pages' scroll views take this room with `under_bars`.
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

/// Places the bar. A floating bar (its `side_inset` is above 0) lies over the page, and `inset`
/// gets the room it covers. Touches beside its capsule go through to the page. An attached bar sits
/// below the page.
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

/// The shown tab and its navigator, for the bar's `on_open`.
type Shown = Rc<Cell<Option<(Tab, Navigator)>>>;

/// A tap on the tab already shown goes back to its root.
fn pop_chosen_tab(shown: &Shown, index: usize) {
    if let Some((tab, nav)) = shown.get()
        && tab == Tab::from_index(index)
    {
        while nav.pop() {}
    }
}

/// A tab: a new navigator on the tab's page, and a back handler for its root.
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

fn root_page(g: Gallery, tab: Tab) -> Box<dyn View> {
    match tab {
        Tab::Home => Box::new(counted_home(home::screen(g))),
        Tab::Pages => Box::new(pages::screen(g)),
        Tab::Fields => Box::new(fields::screen(g)),
        Tab::Lab => Box::new(lab::screen(g)),
    }
}

/// Makes Back at the root of any tab but Home show the Home tab. The handler exists only there, so
/// that a pushed page has the navigator's own, with its predictive back.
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
    hide_from_readers(cx, slot);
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
