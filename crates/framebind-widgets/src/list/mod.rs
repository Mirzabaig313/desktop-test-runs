//! The virtual list: a scroll view that builds only the rows near the viewport.
//!
//! The rows are absolutely placed in one content box, so building or dropping a row moves no other.
//! A memo of the offset and the viewport gives the range of rows to build, and keyed children
//! follow it. Each row's index is a signal, so a row whose item moves is placed again and not
//! rebuilt.
//!
//! In a measured list ([`VirtualList::measured`]) the rows sit where the height index puts them
//! (`measured`), and the rows on screen stay still when a row above them changes its height
//! (`anchor`). The virtual grid mounts its cells with the same [`mount_rows`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, MAX_DP, Memo, Offsets, Position, Role, Semantics,
    Signal, View, memo, on_cleanup, signal, untrack, warn,
};

use crate::grid::Cells;
use crate::refresh::Refresh;
use crate::scroll::{Inset, InsetSource, RowCall, finite, scroll_view_over};
use crate::{ContentInset, ScrollBar, ScrollHandle, ScrollPhase, ScrollView};

mod anchor;
mod heights;
mod measured;
mod sticky;

use anchor::find_item;
use measured::Measured;
pub(crate) use sticky::Copied;
use sticky::{Headers, IsHeader, Sticky};

/// Rows built beyond each edge of the viewport.
const BUFFER: usize = 4;
/// In dp. A list of rows without a height would build all of them at once.
pub(crate) const MIN_ROW_HEIGHT: f32 = 1.0;

pub(crate) type BuildRow = Rc<dyn Fn(usize, &mut BuildCx) -> ElementId>;

#[derive(Clone)]
pub(crate) enum Place {
    /// Rows of this many dp.
    Fixed(f32),
    /// Rows as tall as their content.
    Measured(Rc<Measured>),
}

impl Place {
    /// In dp. Tracked.
    fn top_dp(&self, row: usize) -> f32 {
        match self {
            Place::Fixed(height) => row as f32 * height,
            Place::Measured(m) => m.top_dp(row),
        }
    }

    /// The row at `offset` dp (tracked), which can be past the last one.
    fn row_at(&self, offset: f32) -> usize {
        match self {
            Place::Fixed(height) => (offset / height) as usize,
            Place::Measured(m) => m.row_at(offset),
        }
    }
}

#[derive(Clone)]
pub(crate) enum Slots {
    Rows(Place),
    Cells(Rc<Cells>),
}

pub(crate) struct Mount {
    pub(crate) body: ElementId,
    pub(crate) range: Memo<(usize, usize)>,
    pub(crate) row: BuildRow,
    pub(crate) slots: Slots,
    /// Builds the copy of a pinned header, for a list with sticky rows.
    pub(crate) copied: Option<Copied>,
}

/// Mounts the rows for the key type that was chosen.
pub(crate) type MountRows = Box<dyn FnOnce(&mut BuildCx, Mount)>;

/// A virtual list: see [`virtual_list`].
#[must_use]
pub struct VirtualList {
    len: Rc<dyn Fn() -> usize>,
    row_height: f32,
    measured: bool,
    row: BuildRow,
    offset: Option<Signal<f32>>,
    extent: Option<f32>,
    mount: MountRows,
    on_phase: Option<Box<dyn FnMut(ScrollPhase)>>,
    handle: Option<ScrollHandle>,
    scroll_bar: ScrollBar,
    inset: InsetSource,
    refresh: Option<Refresh>,
    sticky: Option<IsHeader>,
}

/// A vertical list of `len()` rows, each `row_height` dp tall, that builds only the rows in the
/// viewport and 4 more on each side. It scrolls as a [`scroll_view`](crate::scroll_view) does.
///
/// `row(index)` builds a row when it comes near. The row is dropped, with its state, when it goes
/// out of that range. A taller row overflows into the next one: use [`VirtualList::measured`] for
/// rows of different heights.
///
/// - The list fills the room its parent gives it along the main axis and asks for none. In a parent
///   without a definite size, such as another scroll's content, give it an
///   [`extent`](VirtualList::extent).
/// - `len` is tracked. `row` is not: a row whose data changes reads it inside its own bindings.
/// - Rows are keyed by index. When items are inserted, removed or moved, set a
///   [`key`](VirtualList::key), or let the rows read their data by index.
/// - The content is at most [`MAX_DP`] dp tall. The rows past that are cut, with one `ListRowsCut`
///   warning ([`App::take_warnings`](framebind_core::App::take_warnings)) and a panic in debug
///   builds.
/// - Screen readers get a list of `len()` items, where each built row is an item with its index.
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{list_row, virtual_list};
///
/// /// Ten thousand rows of 56 dp, of which only those on the screen exist.
/// fn app() -> impl View {
///     let notes = signal((1..=10_000).map(|n| format!("Note {n}")).collect::<Vec<_>>());
///     virtual_list(
///         move || notes.with(Vec::len),
///         56.0,
///         move |index| {
///             list_row(move || notes.with(|n| n.get(index).cloned().unwrap_or_default()))
///         },
///     )
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn virtual_list<V: View + 'static>(
    len: impl Fn() -> usize + 'static,
    row_height: f32,
    row: impl Fn(usize) -> V + 'static,
) -> VirtualList {
    let row_height = if row_height.is_finite() {
        row_height.max(MIN_ROW_HEIGHT)
    } else {
        MIN_ROW_HEIGHT
    };
    VirtualList {
        len: Rc::new(len),
        row_height,
        measured: false,
        row: Rc::new(move |i, cx| row(i).build(cx)),
        offset: None,
        extent: None,
        mount: Box::new(|cx, m| mount_rows(cx, m, |i| i)),
        on_phase: None,
        handle: None,
        scroll_bar: ScrollBar::Look,
        inset: InsetSource::None,
        refresh: None,
        sticky: None,
    }
}

impl VirtualList {
    /// Makes each row as tall as its content. `row_height` is then the estimate for the rows that
    /// have not been laid out yet.
    ///
    /// - The rows on screen stay where they are when a row above them takes a new height.
    /// - With a [`key`](VirtualList::key), the item at the top of the viewport also stays there
    ///   when items above it are inserted, removed or moved, by at most 1,000 rows. At the very top
    ///   of the list a new first item shows.
    /// - A row keeps its height when it goes out of range. After a change of the width or the font
    ///   scale, or of the items, that height can be wrong until the row is built again.
    /// - The list holds at most 1,048,576 rows. If they turn out much taller than the estimate, the
    ///   last ones can lie past [`MAX_DP`], out of reach.
    /// - The [offset](VirtualList::offset) is not `index × row_height`: go to a row with a
    ///   [handle](VirtualList::handle).
    ///
    /// ```
    /// use framebind_widgets::{text, virtual_list};
    ///
    /// // Notes of one line or of many, estimated 72 dp tall.
    /// let notes = virtual_list(|| 10_000, 72.0, |i| text("A line. ".repeat(i % 40))).measured();
    /// ```
    pub fn measured(mut self) -> Self {
        self.measured = true;
        self
    }

    /// Keys the rows by `f(index)`, such as an item's id, and not by index. A row then keeps its
    /// state when items are inserted or removed, and moves with its item.
    ///
    /// `f` is tracked. Keys must be unique: of rows with equal keys only the first is built.
    /// `row(index)` is called once per row, with the index at that time, so a row that needs its
    /// item later must keep the item's id.
    pub fn key<K: Eq + Hash + Clone + 'static>(mut self, f: impl Fn(usize) -> K + 'static) -> Self {
        self.mount = Box::new(move |cx, m| mount_rows(cx, m, f));
        self
    }

    /// Binds the scroll offset to `s`, both ways. Setting it to `i as f32 * row_height` brings row
    /// `i` to the top, except in a [measured](VirtualList::measured) list, where rows have other
    /// heights.
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// The list's length along its parent's main axis, in dp. For a parent without a definite size.
    pub fn extent(mut self, dp: f32) -> Self {
        self.extent = Some(dp);
        self
    }

    /// Calls `f` with the new [`ScrollPhase`] each time it changes.
    pub fn on_phase(mut self, f: impl FnMut(ScrollPhase) + 'static) -> Self {
        self.on_phase = Some(Box::new(f));
        self
    }

    /// Binds `handle` to the list. [`ScrollHandle::jump_to_row`] and
    /// [`ScrollHandle::animate_to_row`] bring a row to the top, or the last row for an index past
    /// the end.
    ///
    /// In a [measured](VirtualList::measured) list the row stays at the top while the rows around
    /// it are measured.
    pub fn handle(mut self, handle: ScrollHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Whether the list draws a scroll bar. By default the look and the density decide. In a
    /// [measured](VirtualList::measured) list the thumb's length changes as rows are measured.
    pub fn scroll_bar(mut self, bar: ScrollBar) -> Self {
        self.scroll_bar = bar;
        self
    }

    /// Keeps room above the first row and below the last for bars that float over the list, as
    /// [`ScrollView::content_inset`](crate::ScrollView::content_inset) does. The rows scroll under
    /// the bars, and a handle brings a row to rest just below the top bar.
    pub fn content_inset(mut self, inset: Signal<ContentInset>) -> Self {
        self.inset = InsetSource::Own(inset);
        self
    }

    /// Takes the inset of the nearest [`bars_inset`](crate::bars_inset) around the list.
    pub fn under_bars(mut self) -> Self {
        self.inset = InsetSource::Bars;
        self
    }

    /// Lets a pull down at the top refresh the list, even an empty one. See
    /// [`refresh`](crate::refresh).
    pub fn refresh(mut self, refresh: Refresh) -> Self {
        self.refresh = Some(refresh);
        self
    }

    /// Makes the rows for which `is_header(index)` is true stick to the top of the list, below a
    /// [content inset](VirtualList::content_inset), while their section scrolls. The next header
    /// pushes them up.
    ///
    /// ```
    /// use framebind_widgets::{text, virtual_list};
    ///
    /// // A header before every nine rows.
    /// let list = virtual_list(|| 1_000, 48.0, |i| text(format!("Row {i}")))
    ///     .sticky_rows(|i| i % 10 == 0);
    /// ```
    ///
    /// - What sticks is a second build of the header's row. Keep a header's state outside the row,
    ///   and give the header a fill, or the rows show through it.
    /// - Screen readers and the keyboard find each header once. The rows that the focus, a page or
    ///   a [handle](VirtualList::handle) brings in stop below the pinned header.
    /// - `is_header` is tracked, and is asked for every row when what it reads or the number of
    ///   rows changes. Keep it quick.
    /// - A [`FocusHandle`](framebind_core::FocusHandle) or a [`ScrollHandle`] bound inside a header
    ///   names the pinned copy while there is one.
    pub fn sticky_rows(mut self, is_header: impl Fn(usize) -> bool + 'static) -> Self {
        self.sticky = Some(Box::new(is_header));
        self
    }
}

/// The rows to build, `first..end`: the visible ones, also those under the bars, and [`BUFFER`]
/// more on each side. `offset` is counted from the rows' top. Empty when it lies past the end,
/// which happens for one layout after the list shrank.
pub(crate) fn visible_range(
    offset: f32,
    viewport: f32,
    row_height: f32,
    len: usize,
) -> (usize, usize) {
    if len == 0 {
        return (0, 0);
    }
    let offset = finite(offset);
    let viewport = finite(viewport).max(0.0);
    // `as` saturates.
    let top = (offset / row_height).floor().max(0.0) as usize;
    let bottom = ((offset + viewport) / row_height).ceil().max(0.0) as usize;
    let end = bottom.saturating_add(BUFFER).min(len);
    let first = top.saturating_sub(BUFFER).min(end);
    (first, end)
}

impl View for VirtualList {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let VirtualList {
            len,
            row_height,
            measured,
            row,
            offset,
            extent,
            mount,
            on_phase,
            handle,
            scroll_bar,
            inset,
            refresh,
            sticky,
        } = self;
        // Here, where a `bars_inset` around the list is found.
        let inset = inset.resolve();
        let offset = offset.unwrap_or_else(|| signal(0.0));
        let place = if measured {
            Place::Measured(Rc::new(Measured::new(row_height, inset)))
        } else {
            Place::Fixed(row_height)
        };
        let max_rows = if measured {
            measured::max_rows(row_height)
        } else {
            (MAX_DP / row_height).floor() as usize
        };
        let warned = Cell::new(false);
        let rows = Rc::new(move || {
            let n = len();
            if n > max_rows && !warned.replace(true) {
                warn_cut(n, max_rows);
            }
            n.min(max_rows)
        });
        let count = Rc::clone(&rows);
        let sticky = sticky.map(|is_header| Sticky::new(row_height, is_header, rows.clone()));
        let headers = sticky.map(|sticky| sticky.headers);
        let cover = sticky.map(Sticky::cover);
        if let (Place::Measured(m), Some(headers)) = (&place, headers) {
            m.set_headers(headers);
        }
        let row_call = handle.map(|_| match &place {
            Place::Fixed(rh) => fixed_row_calls(rows.clone(), *rh, headers),
            Place::Measured(m) => m.row_calls(rows.clone()),
        });
        let scroll_hook = match &place {
            Place::Fixed(_) => None,
            Place::Measured(m) => Some(m.scroll_hook()),
        };
        let semantics = move || Semantics {
            role: Role::List,
            set_size: Some(count()),
            ..Semantics::default()
        };
        let view = scroll_view_over(
            move |cx, viewport, shown| {
                let body = cx.element();
                let mut content = body;
                let copied = sticky.map(|sticky| {
                    let (both, copied) = sticky.wrap(cx, body, place.clone(), (shown, inset));
                    content = both;
                    copied
                });
                let range = match &place {
                    Place::Fixed(rh) => {
                        bind_fixed_body(cx, body, (rows, *rh), viewport, (shown, inset))
                    }
                    Place::Measured(m) => m.bind_body(cx, body, rows, viewport, shown),
                };
                mount(
                    cx,
                    Mount {
                        body,
                        range,
                        row,
                        slots: Slots::Rows(place),
                        copied,
                    },
                );
                vec![content]
            },
            semantics,
        );
        let view = view
            .offset(offset)
            .scroll_bar(scroll_bar)
            .inset_source(inset.source());
        let view = with(view, on_phase, |view, f| view.on_phase(f));
        let view = with(view, handle.zip(row_call), |view, (handle, call)| {
            view.handle(handle).row_call(call)
        });
        let view = with(view, scroll_hook, ScrollView::scroll_hook);
        let view = with(view, refresh, ScrollView::refresh);
        let view = with(view, cover, ScrollView::cover);
        with(view, extent, ScrollView::extent).build(cx)
    }
}

fn with<T>(
    view: ScrollView,
    option: Option<T>,
    give: impl FnOnce(ScrollView, T) -> ScrollView,
) -> ScrollView {
    match option {
        Some(option) => give(view, option),
        None => view,
    }
}

/// Lays out the content box of a list of fixed rows. Returns the range of rows to build at the
/// offset `shown`.
fn bind_fixed_body(
    cx: &mut BuildCx,
    body: ElementId,
    (rows, row_height): (Rc<dyn Fn() -> usize>, f32),
    viewport: ElementId,
    (shown, inset): (Signal<f32>, Inset),
) -> Memo<(usize, usize)> {
    let n = rows.clone();
    cx.bind_layout(body, move || LayoutStyle {
        height: Dimension::Dp(n() as f32 * row_height),
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    let viewport_frame = cx.frame_signal(viewport);
    // The app may dispose of its own offset signal first, so this reads the shown one.
    memo(move || {
        let from_rows = shown.get() - inset.get().start();
        visible_range(from_rows, viewport_frame.get().h, row_height, rows())
    })
}

/// Where a row call goes in a list of fixed rows. The index is clamped to the last row.
fn fixed_row_calls(
    rows: Rc<dyn Fn() -> usize>,
    row_height: f32,
    headers: Option<Headers>,
) -> RowCall {
    Box::new(move |index| {
        let row = index.min(rows().checked_sub(1)?);
        // One row less, for the header pinned over it.
        let under = headers.and_then(|headers| headers.over(row)).is_some();
        Some((row - usize::from(under)) as f32 * row_height)
    })
}

/// Warns once that rows are cut, since they cannot be reached. The warning comes before the assert,
/// so that it is in the log either way.
fn warn_cut(len: usize, max_rows: usize) {
    warn("ListRowsCut", (len - max_rows) as u64);
    debug_assert!(
        len <= max_rows,
        "virtual_list: rows past MAX_DP / row_height (and past MAX_MEASURED_ROWS in a measured \
         list) are cut: {len} rows, {max_rows} fit"
    );
}

/// The layout of a row's slot in the body.
fn slot_layout(top: f32, height: Dimension) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(top),
            start: Some(0.0),
            end: Some(0.0),
            bottom: None,
        },
        height,
        ..LayoutStyle::default()
    }
}

/// Builds the rows of `m.range`, keyed by `key(index)`. Each run of the keys writes the new index
/// of every kept row.
pub(crate) fn mount_rows<K: Eq + Hash + Clone + 'static>(
    cx: &mut BuildCx,
    m: Mount,
    key: impl Fn(usize) -> K + 'static,
) {
    let Mount {
        body,
        range,
        row,
        slots,
        copied,
    } = m;
    let (key, copied) = match copied {
        None => (Key::Own(key), None),
        Some(copied) => {
            let key = Rc::new(key);
            (
                Key::Shared(Rc::clone(&key)),
                Some((copied, key, Rc::clone(&row))),
            )
        }
    };
    // The index signals of the built rows, and each key's index in the latest run.
    let placed: Rc<RefCell<HashMap<K, Signal<usize>>>> = Rc::default();
    let latest: Rc<RefCell<HashMap<K, usize>>> = Rc::default();
    let (p, l, keyed) = (placed.clone(), latest.clone(), slots.clone());
    cx.bind_keyed_children(
        body,
        move || {
            if let Slots::Rows(Place::Measured(m)) = &keyed {
                // `key` and the hash of `K` cannot reach the map that is borrowed here.
                m.follow_item(|row, len| item_row(&p.borrow(), &|i| key.of(i), row, len));
            }
            let (first, end) = range.get();
            if let Slots::Rows(Place::Measured(m)) = &keyed {
                m.set_built((first, end));
            }
            let keys: Vec<K> = (first..end).map(|i| key.of(i)).collect();
            let mut latest = l.borrow_mut();
            latest.clear();
            for (i, k) in (first..end).zip(&keys) {
                latest.entry(k.clone()).or_insert(i);
            }
            // Only queues the slots' effects, so nothing runs while the maps are borrowed.
            for (k, at) in p.borrow().iter() {
                if let Some(&i) = latest.get(k)
                    && at.get_untracked() != i
                {
                    at.set(i);
                }
            }
            keys
        },
        move |cx, k| {
            let i = latest.borrow().get(k).copied().unwrap_or(0);
            let at = signal(i);
            placed.borrow_mut().insert(k.clone(), at);
            let (placed, gone) = (placed.clone(), k.clone());
            on_cleanup(move || {
                placed.borrow_mut().remove(&gone);
            });
            let slot = cx.element();
            match &slots {
                Slots::Rows(Place::Fixed(rh)) => {
                    let rh = *rh;
                    cx.bind_layout(slot, move || {
                        slot_layout(at.get() as f32 * rh, Dimension::Dp(rh))
                    });
                }
                Slots::Rows(Place::Measured(m)) => m.bind_slot(cx, slot, at),
                Slots::Cells(cells) => cells.bind_slot(cx, slot, at),
            }
            cx.bind_semantics(slot, move || Semantics {
                role: Role::ListItem,
                position: Some(at.get()),
                ..Semantics::default()
            });
            let child = row(i, cx);
            cx.set_children(slot, &[child]);
            if let Slots::Rows(Place::Measured(m)) = &slots {
                m.measure_slot(cx, slot, at);
            }
            slot
        },
    );
    if let Some((copied, key, row)) = copied {
        copied.mount(cx, row, move |i| key(i));
    }
}

/// The key function, shared with the copy of a sticky row if there is one.
enum Key<F> {
    Own(F),
    Shared(Rc<F>),
}

impl<F> Key<F> {
    fn of<K>(&self, index: usize) -> K
    where
        F: Fn(usize) -> K,
    {
        match self {
            Key::Own(key) => key(index),
            Key::Shared(key) => key(index),
        }
    }
}

/// The row that now holds the item that was in `row`, or the one that takes its place
/// ([`find_item`]). `None` when `row` was not built. Untracked, because it looks at up to 2,001
/// rows.
fn item_row<K: Eq + Hash>(
    placed: &HashMap<K, Signal<usize>>,
    key: &impl Fn(usize) -> K,
    row: usize,
    len: usize,
) -> Option<usize> {
    untrack(|| {
        placed.values().find(|at| at.get_untracked() == row)?;
        find_item(row, len, |now| {
            placed.get(&key(now)).map(Signal::get_untracked)
        })
    })
}

#[cfg(test)]
mod tests;
