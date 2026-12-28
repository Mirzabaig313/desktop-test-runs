//! Counts how often each page's tree is built, for the tests that check a look, layout or font
//! change rebuilds nothing.

use std::cell::Cell;

use framebind_core::{BuildCx, ElementId, View};

/// A tree whose builds are counted.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Tree {
    Home,
    HomeGlass,
    Pages,
    PagesGlass,
    Fields,
    FieldsGlass,
    Lab,
    LabGlass,
    List,
    /// The List page's virtual list, built again when the row height changes.
    ListRows,
    ListGlass,
    /// The Glass List's virtual list.
    ListGlassRows,
    Desktop,
}

const TREES: usize = Tree::Desktop as usize + 1;

thread_local! {
    static COUNTS: Cell<[u32; TREES]> = const { Cell::new([0; TREES]) };
}

pub(crate) fn bump(tree: Tree) {
    COUNTS.with(|counts| {
        let mut all = counts.get();
        all[tree as usize] += 1;
        counts.set(all);
    });
}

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
