//! The virtual list: a scroll view over `len` rows of one fixed height that builds only the
//! rows near the viewport (spec §5: lists of 10 000 items scroll smoothly).
//!
//! The content is one box `len × row_height` tall, and each built row sits in it at
//! `index × row_height` (absolutely positioned), so building or dropping a row never moves the
//! others. Which rows are built is a memo of the offset and the viewport's size: it changes
//! only when a row crosses the edge of the buffer, and the keyed children (key = index, or the
//! item's key with [`VirtualList::key`]) follow it, keeping the rows that stay (their scopes
//! and state live on). Each row's index is a signal in its scope, so a keyed row whose item
//! moves is placed again without being rebuilt.
//!
//! Fixed-height rows only: variable heights (measured rows, an offset index) are not
//! supported.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, MAX_DP, Memo, Offsets, Position, Role, Semantics,
    Signal, View, memo, on_cleanup, signal, warn,
};

use crate::scroll::{RowTop, finite, scroll_view_over};
use crate::{ScrollHandle, ScrollPhase};

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no list mode reads the index; only its tests do")
)]
mod heights;

/// Rows built beyond each edge of the viewport, so a small scroll shows rows already built.
const BUFFER: usize = 4;
/// Row heights below this (or not finite) are taken as this, in dp: a list of 0-height rows
/// would build every row at once.
const MIN_ROW_HEIGHT: f32 = 1.0;

type BuildRow = Rc<dyn Fn(usize, &mut BuildCx) -> ElementId>;

/// What the rows are mounted with: the body they go in, the range to build, how to build one,
/// and the row height.
struct Mount {
    body: ElementId,
    range: Memo<(usize, usize)>,
    row: BuildRow,
    row_height: f32,
}

/// Mounts the rows in the body with keyed children, for the key type chosen.
type MountRows = Box<dyn FnOnce(&mut BuildCx, Mount)>;

/// A virtual list: see [`virtual_list`].
pub struct VirtualList {
    len: Rc<dyn Fn() -> usize>,
    row_height: f32,
    row: BuildRow,
    offset: Option<Signal<f32>>,
    extent: Option<f32>,
    mount: MountRows,
    on_phase: Option<Box<dyn FnMut(ScrollPhase)>>,
    handle: Option<ScrollHandle>,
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
/// - Fixed heights only: variable-height rows are not supported yet.
/// - To accessibility services it is a list of `len()` items, built or not, that pages and
///   tells its scroll position as a scroll view does; each built row is an item with its
///   index. A page forward builds the rows it brings in.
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
        row: Rc::new(move |i, cx| row(i).build(cx)),
        offset: None,
        extent: None,
        mount: Box::new(|cx, m| mount_rows(cx, m, |i| i)),
        on_phase: None,
        handle: None,
    }
}

impl VirtualList {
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
    /// does: `s.set(i as f32 * row_height)` brings row `i` to the top.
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
    pub fn handle(mut self, handle: ScrollHandle) -> Self {
        self.handle = Some(handle);
        self
    }
}

/// The rows to build, `first..end`, for the viewport `viewport` dp tall at `offset`: the ones it
/// shows (any part of) and [`BUFFER`] more on each side, within `0..len`. Empty when the offset
/// lies past the end (the list shrank under it; the clamp comes with the next layout).
fn visible_range(offset: f32, viewport: f32, row_height: f32, len: usize) -> (usize, usize) {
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
            row_height: rh,
            row,
            offset,
            extent,
            mount,
            on_phase,
            handle,
        } = self;
        let offset = offset.unwrap_or_else(|| signal(0.0));
        // More rows than the content can hold are cut off.
        let max_rows = (MAX_DP / rh).floor() as usize;
        let warned = Cell::new(false);
        let rows = Rc::new(move || {
            let n = len();
            if n > max_rows && !warned.replace(true) {
                warn_cut(n, max_rows);
            }
            n.min(max_rows)
        });
        let count = Rc::clone(&rows);
        // Made only for a handle: a list without one allocates what it did.
        let row_top = handle.map(|_| row_tops(rows.clone(), rh));
        let semantics = move || Semantics {
            role: Role::List,
            set_size: Some(count()),
            ..Semantics::default()
        };
        let view = scroll_view_over(
            move |cx, viewport, shown| {
                let body = cx.element();
                let n = rows.clone();
                cx.bind_layout(body, move || LayoutStyle {
                    height: Dimension::Dp(n() as f32 * rh),
                    shrink: 0.0,
                    ..LayoutStyle::default()
                });
                // Read from the scope the viewport was made in, so it lives as long as this list.
                let viewport_frame = cx.frame_signal(viewport);
                // The offset shown, not `offset`: the app may dispose that one first.
                let range =
                    memo(move || visible_range(shown.get(), viewport_frame.get().h, rh, rows()));
                mount(
                    cx,
                    Mount {
                        body,
                        range,
                        row,
                        row_height: rh,
                    },
                );
                vec![body]
            },
            semantics,
        );
        let view = view.offset(offset);
        let view = match on_phase {
            Some(f) => view.on_phase(f),
            None => view,
        };
        let view = match (handle, row_top) {
            (Some(h), Some(tops)) => view.handle(h).row_top(tops),
            _ => view,
        };
        match extent {
            Some(dp) => view.extent(dp),
            None => view,
        }
        .build(cx)
    }
}

/// The top of each row for a handle's row calls: `index × row_height`, the index clamped to the
/// last of `rows()`; `None` with no rows.
fn row_tops(rows: Rc<dyn Fn() -> usize>, row_height: f32) -> RowTop {
    Box::new(move |index| {
        let last = rows().checked_sub(1)?;
        Some(index.min(last) as f32 * row_height)
    })
}

/// A list longer than its content can hold: said once per list, as rows past the cut are
/// silently unreachable otherwise. The host's log gets the count of rows cut (stderr goes
/// nowhere on Android), queued before the debug assert so it is there either way.
fn warn_cut(len: usize, max_rows: usize) {
    warn("ListRowsCut", (len - max_rows) as u64);
    debug_assert!(
        len <= max_rows,
        "virtual_list: rows past MAX_DP / row_height are cut: {len} rows, {max_rows} fit"
    );
}

/// Builds the rows of `m.range` in `m.body`, keyed by `key(index)`. Each row's index is a
/// signal in its scope that its slot's position reads: every run of the keys writes the new
/// index of each kept row, so a kept row whose item moved is placed again, not rebuilt.
fn mount_rows<K: Eq + Hash + Clone + 'static>(
    cx: &mut BuildCx,
    m: Mount,
    key: impl Fn(usize) -> K + 'static,
) {
    let Mount {
        body,
        range,
        row,
        row_height: rh,
    } = m;
    // The kept rows' index signals, and each key's index in the latest run.
    let placed: Rc<RefCell<HashMap<K, Signal<usize>>>> = Rc::default();
    let latest: Rc<RefCell<HashMap<K, usize>>> = Rc::default();
    let (p, l) = (placed.clone(), latest.clone());
    cx.bind_keyed_children(
        body,
        move || {
            let (first, end) = range.get();
            let keys: Vec<K> = (first..end).map(&key).collect();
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
            cx.bind_layout(slot, move || LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    top: Some(at.get() as f32 * rh),
                    start: Some(0.0),
                    end: Some(0.0),
                    bottom: None,
                },
                height: Dimension::Dp(rh),
                ..LayoutStyle::default()
            });
            cx.bind_semantics(slot, move || Semantics {
                role: Role::ListItem,
                position: Some(at.get()),
                ..Semantics::default()
            });
            let child = row(i, cx);
            cx.set_children(slot, &[child]);
            slot
        },
    );
}

#[cfg(test)]
mod tests;
