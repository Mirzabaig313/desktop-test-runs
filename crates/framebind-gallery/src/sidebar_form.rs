//! The sidebar form, for every `Compact` window (a desktop's): the sidebar of the home screen and the
//! pages, and the selected page beside it. A window too narrow for both hides the sidebar, keeps the
//! page as it is and shows the sidebar over it when asked, which is the `sidebar` widget's own rule.
//! The tab form is every other window's (`tab_form`).
//!
//! The content is one keyed child per selection, a navigator of its own whose root is the page, so
//! one navigator is alive at a time: opening a row drops the pages pushed on the one left. A page
//! pushed from inside a page (the Lab page's S1 frame, a screen of the Lists page) goes over that
//! root and has a Back button. At a root, Back is the platform's: the sidebar keeps no history.
//!
//! The sidebar's button sits in a bar of its own above the page, not in the page's bar, so it stays
//! where it is, with the keyboard focus, while pages come and go.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, ElementId, LayoutStyle, Signal, View, Visual,
};
use framebind_widgets::{
    Navigator, SPACE, icons, navigator, row, sidebar, sidebar_button, theme_source,
};

use crate::tab_form::Navigation;
use crate::{Gallery, Page, counted_home, home};

#[cfg(test)]
use crate::PROBE;

/// The sidebar row of the page shown and its navigator, written when the page is built: a tap on
/// that row takes the page back to its root.
type Shown = Rc<Cell<Option<(usize, Navigator)>>>;

/// The name of the button that hides and shows the sidebar.
const SIDEBAR_BUTTON: &str = "Sidebar";

/// The sidebar form, for a column that fills the window. What the safe area keeps clear is drawn in
/// the colour the sidebar's content panel stands on, as part of the window: the window's chrome under
/// a raised panel, and the page's own under a flat one.
pub(crate) fn build(
    cx: &mut BuildCx,
    state: impl Fn(Navigator) -> Gallery + Copy + 'static,
    navigation: Navigation,
) -> ElementId {
    let (safe_area, source) = (cx.env().safe_area, theme_source(cx));
    let root = cx.element();
    cx.bind_layout(root, move || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        padding: safe_area.get(),
        ..LayoutStyle::default()
    });
    cx.bind_visual(root, move || {
        let theme = source.get();
        let ground = theme.controls.sidebar.ground();
        Visual::default().background(theme.colors.get(ground))
    });
    let shown = Shown::default();
    let content = content(state, navigation, Rc::clone(&shown));
    let (selected, pane) = (navigation.selected, navigation.pane);
    let mut view = sidebar("Gallery", selected, pane, SIDEBAR_BUTTON, content)
        .row("Home", |r| r.icon(icons::HOUSE))
        .on_open(move |index| {
            if let Some((row, nav)) = shown.get()
                && row == index
            {
                while nav.pop() {}
            }
        });
    for page in Page::ALL {
        view = view.row(page.title(), move |r| r.icon(page.icon()));
    }
    let view = view.build(cx);
    cx.set_children(root, &[view]);
    root
}

/// The bar with the sidebar's button over the page of the row selected.
fn content(
    state: impl Fn(Navigator) -> Gallery + Copy + 'static,
    navigation: Navigation,
    shown: Shown,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let bar = row((sidebar_button(SIDEBAR_BUTTON, navigation.pane),))
            .align(Align::Center)
            .padding_xy(SPACE.m, SPACE.s)
            .build(cx);
        let pages = pages(cx, state, navigation.selected, shown);
        let (column, source) = (cx.element(), theme_source(cx));
        cx.set_children(column, &[bar, pages]);
        fill_column(cx, column);
        // The colour of every page, so the bar and the page under it are one.
        cx.bind_visual(column, move || {
            Visual::default().background(source.get().colors.background)
        });
        column
    }
}

/// One keyed child per selection: a new navigator whose root is the selected page.
fn pages(
    cx: &mut BuildCx,
    state: impl Fn(Navigator) -> Gallery + Copy + 'static,
    selected: Signal<usize>,
    shown: Shown,
) -> ElementId {
    let pages = cx.element();
    fill_column(cx, pages);
    cx.bind_keyed_children(
        pages,
        move || vec![selected.get()],
        move |cx, &selected| {
            let (nav, screens) = navigator(move |nav| root_page(state(nav), selected));
            shown.set(Some((selected, nav)));
            #[cfg(test)]
            PROBE.with(|probe| probe.set(Some(state(nav))));
            screens.build(cx)
        },
    );
    pages
}

/// The page of row `selected`; the home screen for the first one, and past the last.
fn root_page(g: Gallery, selected: usize) -> Box<dyn View> {
    match selected
        .checked_sub(1)
        .and_then(|index| Page::ALL.get(index))
    {
        Some(page) => page.root(g),
        None => Box::new(counted_home(home::screen(g))),
    }
}

/// Makes `e` a column that fills what its parent leaves it.
fn fill_column(cx: &mut BuildCx, e: ElementId) {
    cx.bind_layout(e, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        basis: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
}
