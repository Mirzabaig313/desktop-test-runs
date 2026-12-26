//! The virtual list: a scroll view over `len` rows that builds only the rows near the viewport,
//! so a list of 10 000 items scrolls smoothly. The rows have one fixed height, or, in a
//! measured list, the height of their content.
//!
//! In a list of fixed rows the content is one box `len × row_height` tall, and each built row
//! sits in it at `index × row_height` (absolutely positioned), so building or dropping a row
//! never moves the others. Which rows are built is a memo of the offset and the viewport's size:
//! it changes only when a row crosses the edge of the buffer, and the keyed children (key =
//! index, or the item's key with [`VirtualList::key`]) follow it, keeping the rows that stay
//! (their scopes and state live on). Each row's index is a signal in its scope, so a keyed row
//! whose item moves is placed again without being rebuilt.
//!
//! A measured list ([`VirtualList::measured`]) mounts its rows the same way and differs in where
//! they sit (see `measured` and [`Place`]) and in what moves them: it keeps the rows on screen
//! still when a row above them takes a new height (see `anchor`).
//!
//! A lazy grid ([`virtual_grid`](crate::virtual_grid)) mounts its cells with the same
//! [`mount_rows`], each cell in the place [`Slots::Cells`] gives it.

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

/// Rows built beyond each edge of the viewport, so a small scroll shows rows already built.
const BUFFER: usize = 4;
/// Row heights below this (or not finite) are taken as this, in dp: a list of 0-height rows
/// would build every row at once.
pub(crate) const MIN_ROW_HEIGHT: f32 = 1.0;

pub(crate) type BuildRow = Rc<dyn Fn(usize, &mut BuildCx) -> ElementId>;

/// Where the rows sit and how tall they are.
#[derive(Clone)]
pub(crate) enum Place {
    /// Each row this many dp tall, at its index times that.
    Fixed(f32),
    /// Each row as tall as its content, at the index's top.
    Measured(Rc<Measured>),
}

impl Place {
    /// Row `row`'s top in dp, tracked.
    fn top_dp(&self, row: usize) -> f32 {
        match self {
            Place::Fixed(height) => row as f32 * height,
            Place::Measured(m) => m.top_dp(row),
        }
    }

    /// The row at `offset` dp, tracked. Past the end it is the last row or a later index.
    fn row_at(&self, offset: f32) -> usize {
        match self {
            Place::Fixed(height) => (offset / height) as usize,
            Place::Measured(m) => m.row_at(offset),
        }
    }
}

/// Where the built slots sit: a list's rows, or a grid's cells.
#[derive(Clone)]
pub(crate) enum Slots {
    Rows(Place),
    Cells(Rc<Cells>),
}

/// What the rows are mounted with: the body they go in, the range to build, how to build one,
/// and where they sit.
pub(crate) struct Mount {
    pub(crate) body: ElementId,
    pub(crate) range: Memo<(usize, usize)>,
    pub(crate) row: BuildRow,
    pub(crate) slots: Slots,
    /// A list with sticky rows: what the copy of the pinned one is built with.
    pub(crate) copied: Option<Copied>,
}

/// Mounts the rows in the body with keyed children, for the key type chosen.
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

/// A vertical list of `len()` rows, each `row_height` dp tall, in a [`scroll_view`](crate::scroll_view)
/// (it drags, flings and bounces the same way). Along its parent's main axis it fills what the
/// parent gives it and asks for nothing itself (`flex: 1 1 0`), so a header above it keeps its
/// height. In a parent without a definite size (another scroll's content) that is 0: give it
/// [`VirtualList::extent`]. There is no `fit`, on purpose: a list as long as its content would
/// build every row. Only the
/// rows in the viewport and 4 more on each side are built: `row(index)` builds one when it comes
/// near, in its own scope, which is disposed (with everything the row made) when it goes out of
/// range again. A row that stays in range is kept, with its state, however the list scrolls.
///
/// - Each row is laid out in a box `row_height` tall and as wide as the list, at
///   `index × row_height`; content taller than that overflows into the next row.
/// - `len` is tracked: when it changes the content height follows, the rows past the new end go,
///   and the offset is clamped to the new scroll range (0 when the rows no longer fill the
///   viewport). `len() == 0` is an empty list.
/// - `row` is called untracked: what it reads does not rebuild rows. A row whose data changes
///   reads it inside its own bindings.
/// - Rows are keyed by index unless [`VirtualList::key`] is set: when items are inserted or
///   removed, the rows below then keep their scopes (and the item they were built for), so
///   they must read their data by index to show the new item. Lists whose items move should
///   be keyed by item.
/// - A `row_height` below 1 dp (or not finite) is 1 dp. The content is at most
///   [`MAX_DP`] dp tall, so rows past `MAX_DP / row_height` are cut: the list has only those
///   that fit. It says so once, as a `ListRowsCut` warning with the count of rows cut for
///   the host's log ([`App::take_warnings`](framebind_core::App::take_warnings)), and asserts in
///   debug builds.
/// - [`VirtualList::measured`] makes each row as tall as its content instead, with `row_height`
///   as the estimate.
/// - To accessibility services it is a list of `len()` items, built or not, that pages and
///   tells its scroll position as a scroll view does; each built row is an item with its
///   index. A page forward builds the rows it brings in.
///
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
    /// Makes each row as tall as its content, with `row_height` as the estimate for the rows not
    /// measured: a row is measured once it was built and laid out, again whenever its size
    /// changes, and keeps its height when it goes out of range. A row under 1 dp counts as 1 dp.
    ///
    /// - The list holds at most 1,048,576 rows, and those that fit [`MAX_DP`] at the estimate;
    ///   the rest are cut as a fixed list's are. The content is at most `MAX_DP` tall: rows
    ///   measured taller than the estimate can push the last ones past it, out of reach, with no
    ///   warning.
    /// - After the width or the font scale changes, only the rows built are measured again: a row
    ///   out of range keeps its old height until it is built.
    /// - Heights are kept by index: after rows are inserted or removed, a row out of range counts
    ///   as tall as the row that had its index, until it is built again.
    /// - The rows on screen stay where they are when a row above them takes a new height: the
    ///   offset moves by the change, and a drag, a fling, a bounce or an animated scroll goes on.
    ///   A row in view that takes a new height moves the rows below it only. At the top of the
    ///   list nothing shifts, and when the content gets shorter than the position the list goes to
    ///   its end.
    /// - With [`VirtualList::key`], the item at the top of the viewport stays there too when items
    ///   above it come, go or move, as long as it moves by at most 1,000 rows. When it goes
    ///   itself, the next item in view takes its place. At the top of the list an item put in
    ///   above shows. Keyed by index, the list stays at its offset.
    /// - A scroll back into rows never built (an accessibility page, a fast fling) keeps the row
    ///   that was at the top in its place while the rows it brings in are measured. A page back
    ///   near the start can end a little after it; the next one is at the start.
    /// - The [offset](VirtualList::offset) is a position in the content, not `index × row_height`:
    ///   go to a row with a [handle](VirtualList::handle).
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

    /// Keys the rows by `f(index)` (an item's id) instead of by index, so a row's scope, and
    /// whatever lives in it (a press, a swipe in motion, a spring), moves with its item when
    /// items are inserted or removed: the row is placed at its item's new index without being
    /// built again.
    ///
    /// `f` is tracked: when what it reads changes (the items), the keys are read again. Keys
    /// must be unique: of rows with equal keys only the first is built. `row(index)` is called
    /// once, with the index the item had when its row was built; a row that needs its item
    /// later keeps what it read then (its id, say), not the index.
    pub fn key<K: Eq + Hash + Clone + 'static>(mut self, f: impl Fn(usize) -> K + 'static) -> Self {
        self.mount = Box::new(move |cx, m| mount_rows(cx, m, f));
        self
    }

    /// Binds the scroll offset to `s`, both ways, as [`ScrollView::offset`](crate::ScrollView::offset)
    /// does: `s.set(i as f32 * row_height)` brings row `i` to the top. In a
    /// [measured](VirtualList::measured) list the offset is a position in the content, the sum of
    /// the heights above the viewport's top, not `index × row_height`; it changes when those do.
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// Makes the list `dp` long along its parent's main axis, as
    /// [`ScrollView::extent`](crate::ScrollView::extent) does: for a list inside a parent
    /// without a definite size.
    pub fn extent(mut self, dp: f32) -> Self {
        self.extent = Some(dp);
        self
    }

    /// Calls `f` with the new [`ScrollPhase`] each time it changes, as
    /// [`ScrollView::on_phase`](crate::ScrollView::on_phase) does.
    pub fn on_phase(mut self, f: impl FnMut(ScrollPhase) + 'static) -> Self {
        self.on_phase = Some(Box::new(f));
        self
    }

    /// Binds `handle` to the list, as [`ScrollView::handle`](crate::ScrollView::handle) does.
    /// Its row calls work here: [`ScrollHandle::jump_to_row`] and
    /// [`ScrollHandle::animate_to_row`] bring row `index` (the last row when `index` is past the
    /// end) to the top, at `index × row_height`, as near as the range allows. The rows counted
    /// are the list's after the cut of rows past [`MAX_DP`].
    ///
    /// In a [measured](VirtualList::measured) list they go to the sum of the heights above the
    /// row, estimates included, and the row is kept there: rows measured on the way move the
    /// target of an animated scroll, and rows measured later move nothing on screen.
    pub fn handle(mut self, handle: ScrollHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Whether the list draws a scroll bar, as [`ScrollView::scroll_bar`](crate::ScrollView::scroll_bar)
    /// does: by default as the look and the density say. The thumb is as long as the share of the
    /// rows' height that shows; in a [measured](VirtualList::measured) list that height holds an
    /// estimate for each row that has not been measured, so the thumb's length changes as rows
    /// come in and are measured.
    pub fn scroll_bar(mut self, bar: ScrollBar) -> Self {
        self.scroll_bar = bar;
        self
    }

    /// Keeps `inset`'s room above the first row and below the last for bars that float over the
    /// list, as [`ScrollView::content_inset`](crate::ScrollView::content_inset) does: the rows
    /// scroll under the bars, the rows under them are built, and a handle's row call brings a
    /// row to rest just under the top bar.
    pub fn content_inset(mut self, inset: Signal<ContentInset>) -> Self {
        self.inset = InsetSource::Own(inset);
        self
    }

    /// Takes the inset of the nearest [`bars_inset`](crate::bars_inset) around the list, as
    /// [`ScrollView::under_bars`](crate::ScrollView::under_bars) does.
    pub fn under_bars(mut self) -> Self {
        self.inset = InsetSource::Bars;
        self
    }

    /// Lets a pull down at the top of the list refresh it, as
    /// [`ScrollView::refresh`](crate::ScrollView::refresh) does: see [`refresh`](crate::refresh).
    /// A list with no rows can be pulled too.
    pub fn refresh(mut self, refresh: Refresh) -> Self {
        self.refresh = Some(refresh);
        self
    }

    /// Makes the rows for which `is_header(index)` is true stick: while the rows after a header
    /// scroll, up to the next one, the header stays at the top of the list, just under a
    /// [content inset](VirtualList::content_inset), and the next header pushes it up. In a list
    /// of fixed rows and a [measured](VirtualList::measured) one alike.
    ///
    /// ```
    /// use framebind_widgets::{text, virtual_list};
    ///
    /// // A header before every nine rows.
    /// let list = virtual_list(|| 1_000, 48.0, |i| text(format!("Row {i}")))
    ///     .sticky_rows(|i| i % 10 == 0);
    /// ```
    ///
    /// - What stays is a second build of the header's row, made once the row itself has scrolled
    ///   past the top. So a header's own state (whether its section is folded) belongs outside
    ///   the row, and a header wants a fill of its own, or the rows show through it.
    /// - It takes the header's taps. Accessibility services and the keys reach the header once: its
    ///   own row while part of it shows, else the copy, which they have before the rows.
    /// - A row that takes the focus, a page and a [handle](VirtualList::handle)'s row call stay
    ///   clear of the header at the top: a row called for comes to rest right below its section's
    ///   header, and a header itself at the top.
    /// - A [`FocusHandle`](framebind_core::FocusHandle) or a [`ScrollHandle`] bound inside a header
    ///   names the copy while there is one, and the header's own row again after it.
    /// - `is_header` is tracked. It is asked for every row when what it reads, or the count of
    ///   rows, changes, so keep it quick; the list keeps 4 bytes for each header.
    pub fn sticky_rows(mut self, is_header: impl Fn(usize) -> bool + 'static) -> Self {
        self.sticky = Some(Box::new(is_header));
        self
    }
}

/// The rows to build, `first..end`, for the viewport `viewport` dp tall at `offset` (from the
/// rows' top: the offset less the content inset's start): the ones it shows (any part of, under
/// the bars too) and [`BUFFER`] more on each side, within `0..len`. Empty when the offset
/// lies past the end (the list shrank under it; the clamp comes with the next layout).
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
    // `as` saturates: a huge offset is usize::MAX, clamped to `len` below.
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
        // Resolved here, where a `bars_inset` around the list is found.
        let inset = inset.resolve();
        let offset = offset.unwrap_or_else(|| signal(0.0));
        let place = if measured {
            Place::Measured(Rc::new(Measured::new(row_height, inset)))
        } else {
            Place::Fixed(row_height)
        };
        // More rows than the content (or the height index) can hold are cut off.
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
        // Made only for a handle: a list without one allocates what it did.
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

/// `view` with `option` given to it by `give`, when there is one.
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

/// Binds the content box `body` of a list of fixed rows: `rows() × row_height` tall. Returns the
/// range of rows to build, for the viewport's frame at the offset `shown`.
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
    // Read from the scope the viewport was made in, so it lives as long as this list.
    let viewport_frame = cx.frame_signal(viewport);
    // The offset shown, not the app's: the app may dispose that one first.
    memo(move || {
        let from_rows = shown.get() - inset.get().start();
        visible_range(from_rows, viewport_frame.get().h, row_height, rows())
    })
}

/// What a handle's row calls ask a list of fixed rows: `index × row_height`, the index clamped to
/// the last of `rows()`, less the pinned header's height for a row that one of `headers` covers;
/// `None` with no rows.
fn fixed_row_calls(
    rows: Rc<dyn Fn() -> usize>,
    row_height: f32,
    headers: Option<Headers>,
) -> RowCall {
    Box::new(move |index| {
        let row = index.min(rows().checked_sub(1)?);
        // One row less, for the header over it.
        let under = headers.and_then(|headers| headers.over(row)).is_some();
        Some((row - usize::from(under)) as f32 * row_height)
    })
}

/// A list longer than its content can hold: said once per list, as rows past the cut are
/// silently unreachable otherwise. The host's log gets the count of rows cut (stderr goes
/// nowhere on Android), queued before the debug assert so it is there either way.
fn warn_cut(len: usize, max_rows: usize) {
    warn("ListRowsCut", (len - max_rows) as u64);
    debug_assert!(
        len <= max_rows,
        "virtual_list: rows past MAX_DP / row_height (and past MAX_MEASURED_ROWS in a measured \
         list) are cut: {len} rows, {max_rows} fit"
    );
}

/// A row's slot: `height` tall at `top` dp in the body, as wide as it.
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

/// Builds the rows of `m.range` in `m.body`, keyed by `key(index)`. Each row's index is a
/// signal in its scope that its slot's position reads: every run of the keys writes the new
/// index of each kept row, so a kept row whose item moved is placed again, not rebuilt.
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
    // The kept rows' index signals, and each key's index in the latest run.
    let placed: Rc<RefCell<HashMap<K, Signal<usize>>>> = Rc::default();
    let latest: Rc<RefCell<HashMap<K, usize>>> = Rc::default();
    let (p, l, keyed) = (placed.clone(), latest.clone(), slots.clone());
    cx.bind_keyed_children(
        body,
        move || {
            if let Slots::Rows(Place::Measured(m)) = &keyed {
                // `key` and `K`'s hash run while the map is borrowed: they cannot reach it.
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
            // Only queues the slots' layout effects; nothing runs while the maps are borrowed.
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

/// The rows' key function: the rows' alone, or shared with the copy of a sticky row.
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

/// The row that holds now the item that was in row `row`, of `len`, when the rows were `placed`
/// last, or the one that takes its place ([`find_item`]). `None` when that row was not built. Read
/// untracked: up to 2,001 rows are looked at, and the keys of the rows built are read right after.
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
