//! Sticky rows: the header of the section at the viewport's top stays there while the section
//! scrolls under it, and the next header pushes it up.
//!
//! The rows are left as they are, headers among them. A header whose own row has scrolled past
//! the top is built a second time, as a copy, in a strip over the rows: a box as large as the
//! list's body, after it in the tree, so tree order paints the copy over the rows and under the
//! scroll bar, the refresh indicator and whatever covers the list. The strip's transform holds
//! the copy at the viewport's top (under the bars, where the content inset puts the rows' top),
//! or as far above it as the next header has pushed it. The strip is as long as the rows because
//! a box out of view paints none of its children.
//!
//! Scrolling inside a section changes that transform alone. A new section swaps the copy, which
//! is keyed by the header's key, so a keyed list's copy follows its item.
//!
//! The view keeps a focused row and a page clear of the copy: [`Sticky::cover`] is what the copy
//! hides of the viewport, on top of the content inset.

use std::hash::Hash;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutFrame, LayoutStyle, Memo, Role, Semantics, Signal,
    Transform, effect, memo, signal, untrack,
};

use super::measured::Measured;
use super::{BuildRow, Place, slot_layout};
use crate::containers::{fill_parent, hidden};
use crate::scroll::Inset;

/// Whether the row at an index is a header.
pub(super) type IsHeader = Box<dyn Fn(usize) -> bool>;

/// The header whose copy shows, and the one after it in the list.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    header: usize,
    next: Option<usize>,
    /// Part of the header's own row is in the viewport, under the copy or the bars.
    own_row_shows: bool,
}

/// The indices of a list's headers, sorted: at most one for each row the list holds.
#[derive(Clone, Copy)]
pub(super) struct Headers(Memo<Vec<u32>>);

impl Headers {
    /// The last header at or before `row`, and the one after it. Read untracked.
    pub(super) fn around(self, row: usize) -> Option<(usize, Option<usize>)> {
        untrack(|| {
            self.0.with(|headers| {
                let after = headers.partition_point(|&header| header as usize <= row);
                let header = headers[after.checked_sub(1)?] as usize;
                Some((header, headers.get(after).map(|&next| next as usize)))
            })
        })
    }

    /// The header pinned over `row` when that row comes to the top: `None` for a header itself.
    /// Read untracked.
    pub(super) fn over(self, row: usize) -> Option<usize> {
        let (header, _) = self.around(row)?;
        (header != row).then_some(header)
    }

    /// Brings the list up to date, which runs the app's code: called before the height index is
    /// borrowed, so none of it runs under the borrow.
    pub(super) fn refresh(self) {
        untrack(|| self.0.with(|_| ()));
    }
}

/// The sticky headers of one list. `Copy`: signals and memos of the list's scope.
#[derive(Clone, Copy)]
pub(super) struct Sticky {
    pub(super) headers: Headers,
    /// The copy's height in dp: a fixed row's, or the last copy's as laid out.
    height: Signal<f32>,
    /// What the copy covers at the viewport's start, in dp: 0 in a list with no header.
    cover: Signal<f32>,
}

impl Sticky {
    /// In a list of `rows()` rows, each `row_height` dp tall or estimated so.
    pub(super) fn new(row_height: f32, is_header: IsHeader, rows: Rc<dyn Fn() -> usize>) -> Self {
        let headers = memo(move || {
            let found = (0..rows()).filter(|&i| is_header(i));
            found.map(|i| i as u32).collect::<Vec<u32>>()
        });
        Sticky {
            headers: Headers(headers),
            height: signal(row_height),
            cover: signal(0.0),
        }
    }

    /// What the copy covers of the viewport, for the view.
    pub(super) fn cover(self) -> Signal<f32> {
        self.cover
    }

    /// Puts the strip over the rows in `body`: returns the box that holds both, and what the
    /// mount builds the copy with. `shown` is the offset shown.
    pub(super) fn wrap(
        self,
        cx: &mut BuildCx,
        body: ElementId,
        place: Place,
        (shown, inset): (Signal<f32>, Inset),
    ) -> (ElementId, Copied) {
        let headers = self.headers.0;
        let copied = signal(None);
        effect(move || {
            let some = headers.with(|headers| !headers.is_empty());
            set(self.cover, if some { self.height.get() } else { 0.0 });
        });
        let strip = cx.element();
        // The rows under it take the touches beside the copy.
        cx.set_pass_through(strip, true);
        // Painted after the rows, and read before them.
        cx.set_pinned(strip, true);
        cx.bind_layout(strip, fill_parent);
        let (tops, height) = (place.clone(), self.height);
        cx.bind_transform(strip, move || {
            let Some(Shown { next, .. }) = copied.get() else {
                return Transform::default();
            };
            let offset = shown.get();
            // Its lower edge is never below the next header's top.
            let pushed = next.map_or(offset, |next| tops.top_dp(next) - height.get());
            Transform::translate(0.0, offset.min(pushed))
        });
        let both = cx.element();
        cx.set_children(both, &[body, strip]);
        cx.bind_layout(both, || LayoutStyle {
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        let copy = Copied {
            strip,
            copied,
            headers,
            shown,
            inset,
            place,
            height,
        };
        (both, copy)
    }
}

/// The header to copy at `offset`, of the sorted `headers`: the last one whose row starts above
/// the offset, when no other header starts at it. `None` at the list's start and above the first
/// header. The viewport starts at `top`, above the offset by the bars over it.
fn header_over(headers: &[u32], place: &Place, (offset, top): (f32, f32)) -> Option<Shown> {
    if headers.is_empty() || offset.is_nan() || offset <= 0.0 {
        return None;
    }
    let row = place.row_at(offset);
    let after = headers.partition_point(|&header| header as usize <= row);
    let header = headers[after.checked_sub(1)?] as usize;
    (place.top_dp(header) < offset).then(|| Shown {
        header,
        next: headers.get(after).map(|&next| next as usize),
        own_row_shows: place.top_dp(header + 1) > top,
    })
}

fn set(signal: Signal<f32>, value: f32) {
    if signal.get_untracked().to_bits() != value.to_bits() {
        signal.set(value);
    }
}

/// What the mount builds the copy with.
pub(crate) struct Copied {
    strip: ElementId,
    /// Which header it is. A signal written on a change, not a memo, whose run on each frame of a
    /// scroll would touch the heap.
    copied: Signal<Option<Shown>>,
    headers: Memo<Vec<u32>>,
    shown: Signal<f32>,
    inset: Inset,
    place: Place,
    height: Signal<f32>,
}

impl Copied {
    /// Builds the copy in its strip with the list's `row`, keyed by `key` as the rows are. While
    /// the header's own row shows, that row speaks for it and the copy is hidden from
    /// accessibility services and the keys; else the copy is the header's list item. Its handlers
    /// take taps as the row's do.
    pub(super) fn mount<K: Eq + Hash + Clone + 'static>(
        self,
        cx: &mut BuildCx,
        row: BuildRow,
        key: impl Fn(usize) -> K + 'static,
    ) {
        let Copied {
            strip,
            copied,
            headers,
            shown,
            inset,
            place,
            height,
        } = self;
        let at = place.clone();
        // Made after the rows' own effect, which moves a measured list with its items: so the
        // header is looked for where the list is then, and the copy goes with its item.
        effect(move || {
            let offset = shown.get();
            let top = offset - inset.get().start();
            let now = headers.with(|headers| header_over(headers, &at, (offset, top)));
            if copied.get_untracked() != now {
                copied.set(now);
            }
        });
        cx.bind_keyed_children(
            strip,
            move || {
                let header = copied.get().map(|shown| shown.header);
                header.map(&key).into_iter().collect()
            },
            move |cx, _| {
                let header = copied.get_untracked().map_or(0, |shown| shown.header);
                let slot = cx.element();
                let tall = match place {
                    Place::Fixed(height) => Dimension::Dp(height),
                    Place::Measured(_) => Dimension::Auto,
                };
                cx.bind_layout(slot, move || slot_layout(0.0, tall));
                cx.bind_semantics(slot, move || match copied.get() {
                    Some(shown) if !shown.own_row_shows => Semantics {
                        role: Role::ListItem,
                        position: Some(shown.header),
                        ..Semantics::default()
                    },
                    _ => hidden(),
                });
                let child = row(header, cx);
                cx.set_children(slot, &[child]);
                if let Place::Measured(list) = &place {
                    tell_height(cx.frame_signal(slot), Rc::clone(list), copied, height);
                }
                slot
            },
        );
    }
}

/// Writes the laid-out height of the copy whose slot has `frame` to `height`, and to a measured
/// `list` as the height of the header that `copied` names.
fn tell_height(
    frame: Signal<LayoutFrame>,
    list: Rc<Measured>,
    copied: Signal<Option<Shown>>,
    height: Signal<f32>,
) {
    effect(move || {
        let laid_out = frame.get().h;
        if laid_out <= 0.0 {
            return;
        }
        set(height, laid_out);
        if let Some(shown) = copied.get_untracked() {
            list.measure_header(shown.header, laid_out);
        }
    });
}
