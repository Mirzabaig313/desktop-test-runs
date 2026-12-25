//! How many times this thread built each page's tree, for the tests that check a look, layout or
//! font change builds nothing again. Test builds only: the pages bump a count where they build.

use std::cell::Cell;

use framebind_core::{BuildCx, ElementId, View};

/// A tree the tests count the builds of.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Tree {
    /// The home screen (`counted_home`).
    Home,
    /// The Glass home screen.
    HomeGlass,
    /// The Pages page's Soft tree.
    Pages,
    /// The Glass Pages page.
    PagesGlass,
    /// The Fields page's Soft tree.
    Fields,
    /// The Glass Fields page.
    FieldsGlass,
    /// The Lab page's Soft tree.
    Lab,
    /// The Glass Lab page.
    LabGlass,
    /// The List page.
    List,
    /// The List page's list of rows: once for the page, and again when the row height changes.
    ListRows,
    /// The Glass List tree.
    ListGlass,
    /// The Glass List's virtual list.
    ListGlassRows,
    /// The Desktop page.
    Desktop,
}

const TREES: usize = Tree::Desktop as usize + 1;

thread_local! {
    static COUNTS: Cell<[u32; TREES]> = const { Cell::new([0; TREES]) };
}

/// Counts one build of `tree`.
pub(crate) fn bump(tree: Tree) {
    COUNTS.with(|counts| {
        let mut all = counts.get();
        all[tree as usize] += 1;
        counts.set(all);
    });
}

/// How many times this thread built `tree`.
pub(crate) fn count(tree: Tree) -> u32 {
    COUNTS.with(|counts| counts.get()[tree as usize])
}

/// `view`, counted as a build of `tree` each time it builds.
pub(crate) fn counted(tree: Tree, view: impl View) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        bump(tree);
        view.build(cx)
    }
}
