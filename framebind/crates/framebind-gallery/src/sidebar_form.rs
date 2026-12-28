//! The gallery in a `Compact` window: a sidebar of Home and the pages beside the selected page. The
//! `sidebar` widget hides itself in a narrow window.
//!
//! Each selection is a new navigator, so opening a row drops the pages pushed on the last one. The
//! sidebar's button has a bar of its own above the page, so it keeps its place and the focus while
//! pages change.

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

/// The selected row and its navigator. A tap on that row goes back to its root.
type Shown = Rc<Cell<Option<(usize, Navigator)>>>;

const SIDEBAR_BUTTON: &str = "Sidebar";

/// The safe area is drawn in the colour that the sidebar's content panel stands on.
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
        // The pages' background, so that the bar and the page look like one.
        cx.bind_visual(column, move || {
            Visual::default().background(source.get().colors.background)
        });
        column
    }
}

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

/// The page of row `selected`, where row 0 is the home screen.
fn root_page(g: Gallery, selected: usize) -> Box<dyn View> {
    match selected
        .checked_sub(1)
        .and_then(|index| Page::ALL.get(index))
    {
        Some(page) => page.root(g),
        None => Box::new(counted_home(home::screen(g))),
    }
}

fn fill_column(cx: &mut BuildCx, e: ElementId) {
    cx.bind_layout(e, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        basis: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
}
