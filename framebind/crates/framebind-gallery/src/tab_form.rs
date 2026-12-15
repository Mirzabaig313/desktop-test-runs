//! The tab form: the shared navigation state and the shell around the pages.
//!
//! Every window shows the narrow form for now: the bottom tab bar, and above it one keyed child
//! per tab, each a navigator of its own whose root is the tab's page. One navigator is alive at a
//! time (nested navigators are not supported), so a tab switch drops the pages pushed on the tab
//! left. A page opened from a row is pushed on the shown tab's navigator and the bar stays.
//!
//! [`Navigation`] holds what the shell and every page share: the page shown (`selected`, the
//! place a wide form's sidebar reads), the tab and the layout. [`selection_of`] and [`place_of`]
//! map between a selection and a tab. The bar hides while the soft keyboard is up
//! (`Env::keyboard_inset` above 0), whatever has the focus.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BackEvent, BuildCx, Dimension, Direction, Edges, ElementId, IconData, LayoutStyle, Position,
    Semantics, Signal, View, effect, memo, signal, untrack,
};
use framebind_widgets::{Navigator, icons, navigator, tab_bar};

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

/// The selection that shows `pushed` over `tab`, or `tab` at its root: 0 is the home screen and a
/// page is its place in [`Page::ALL`] plus 1. The Pages tab at its root has no row in a sidebar,
/// so it reads as Home.
pub(crate) fn selection_of(tab: Tab, pushed: Option<Page>) -> usize {
    match (pushed, tab) {
        (Some(page), _) => page.index() + 1,
        (None, Tab::Fields) => Page::Fields.index() + 1,
        (None, Tab::Lab) => Page::Lab.index() + 1,
        (None, Tab::Home | Tab::Pages) => 0,
    }
}

/// The tab, and the page pushed over its root, that show `selected`. Home, Fields and Lab have a
/// tab of their own; any other page is pushed over the Pages page. A selection past the last page
/// is Home.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the wide form's sidebar reads it; only the tests do until that form is built"
    )
)]
pub(crate) fn place_of(selected: usize) -> (Tab, Option<Page>) {
    let Some(page) = selected.checked_sub(1).and_then(|i| Page::ALL.get(i)) else {
        return (Tab::Home, None);
    };
    match page {
        Page::Fields => (Tab::Fields, None),
        Page::Lab => (Tab::Lab, None),
        other => (Tab::Pages, Some(*other)),
    }
}

/// What the shell and every page share, made once beside the gallery's other state so it outlives
/// each build of the shell. `Copy`; UI thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Navigation {
    /// The page shown, as [`selection_of`] numbers it. It is written when a tab is built or a
    /// page is opened.
    pub(crate) selected: Signal<usize>,
    /// The shown tab's place in [`Tab::ALL`]: the signal the tab bar chooses with.
    tab: Signal<usize>,
    /// Which tree each page shows.
    pub(crate) layout: Signal<Layout>,
}

impl Navigation {
    /// The state with `tab` shown and `layout` as the layout.
    pub(crate) fn new(tab: Tab, layout: Layout) -> Navigation {
        Navigation {
            selected: signal(selection_of(tab, None)),
            tab: signal(tab.index()),
            layout: signal(layout),
        }
    }

    /// The tab shown, tracked.
    pub(crate) fn tab(self) -> Tab {
        Tab::from_index(self.tab.get())
    }

    /// Shows `tab`. Its navigator is a new one, so the pages pushed on the tab left are dropped.
    pub(crate) fn show_tab(self, tab: Tab) {
        self.tab.set(tab.index());
    }
}

impl Gallery {
    /// Goes back from the page shown: pops a pushed page; on a tab root other than Home shows
    /// the Home tab. False on the home screen's root, which is the platform's to go back from.
    pub(crate) fn back(self) -> bool {
        if self.nav.pop() {
            return true;
        }
        if self.navigation.tab() == Tab::Home {
            return false;
        }
        self.navigation.show_tab(Tab::Home);
        true
    }

    /// Pushes a page on the shown tab and records it as the page shown.
    pub(crate) fn push_page<V: View + 'static>(
        self,
        page: Page,
        screen: impl FnOnce() -> V + 'static,
    ) {
        self.navigation
            .selected
            .set(selection_of(self.navigation.tab(), Some(page)));
        self.nav.push(screen);
    }
}

/// The shell: the shown tab's page over the tab bar, in one column that fills the window. The bar
/// hides while the soft keyboard is up; a field focused with no soft keyboard (a hardware one, or
/// the keyboard closed with Back) keeps it.
pub(crate) fn shell(
    cx: &mut BuildCx,
    state: impl Fn(Navigator) -> Gallery + Copy + 'static,
    navigation: Navigation,
) -> ElementId {
    let env = cx.env();
    let (keyboard_inset, safe_area) = (env.keyboard_inset, env.safe_area);
    // A memo, so a keyboard that changes its height reruns neither the bar nor the padding.
    let keyboard_up = memo(move || keyboard_inset.get() > 0.0);
    let root = cx.element();
    crate::bind_fill(cx, root);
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
    cx.bind_keyed_children(
        content,
        move || vec![tab.get()],
        move |cx, &index| build_tab(cx, state, navigation, &building, Tab::from_index(index)),
    );
    let mut bar = tab_bar(navigation.tab)
        .hidden(move || keyboard_up.get())
        .on_open(move |index| pop_chosen_tab(&shown, index));
    for tab in Tab::ALL {
        bar = bar.tab(tab.label(), move |t| t.icon(tab.icon()));
    }
    let bar = bar.build(cx);
    cx.set_children(root, &[content, bar]);
    root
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
    #[cfg(test)]
    PROBE.with(|p| p.set(Some(state(nav))));
    let holder = cx.element();
    cx.bind_layout(holder, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        ..LayoutStyle::default()
    });
    let screens = screens.build(cx);
    // A page popped back to the tab's root is the tab's own selection again.
    let (selected, can_pop) = (navigation.selected, nav.can_pop());
    effect(move || {
        if !can_pop.get() {
            untrack(|| selected.set(selection_of(tab, None)));
        }
    });
    let catcher = root_back(cx, navigation, tab, can_pop);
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
