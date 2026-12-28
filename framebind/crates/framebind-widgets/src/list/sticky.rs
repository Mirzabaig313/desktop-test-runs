//! Sticky rows: the header of the section at the viewport's top stays there, and the next header
//! pushes it up.
//!
//! Once a header's own row has scrolled past the top, a copy of it is built in a strip over the
//! rows. The strip's transform holds the copy in place, so scrolling inside a section changes only
//! that. The strip is as long as the rows, since a box out of view paints none of its children. The
//! copy has the header's key, so it follows its item.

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

pub(super) type IsHeader = Box<dyn Fn(usize) -> bool>;

/// The header whose copy shows.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    header: usize,
    next: Option<usize>,
    /// Part of the header's own row shows, under the copy or the bars.
    own_row_shows: bool,
}

/// The indices of the headers, sorted.
#[derive(Clone, Copy)]
pub(super) struct Headers(Memo<Vec<u32>>);

impl Headers {
    /// The last header at or before `row`, and the one after it. Untracked.
    pub(super) fn around(self, row: usize) -> Option<(usize, Option<usize>)> {
        untrack(|| {
            self.0.with(|headers| {
                let after = headers.partition_point(|&header| header as usize <= row);
                let header = headers[after.checked_sub(1)?] as usize;
                Some((header, headers.get(after).map(|&next| next as usize)))
            })
        })
    }

    /// The header that is pinned over `row` when that row is at the top. `None` for a header.
    /// Untracked.
    pub(super) fn over(self, row: usize) -> Option<usize> {
        let (header, _) = self.around(row)?;
        (header != row).then_some(header)
    }

    /// Brings the list up to date. This runs the app's code, so call it before the height index is
    /// borrowed.
    pub(super) fn refresh(self) {
        untrack(|| self.0.with(|_| ()));
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sticky {
    pub(super) headers: Headers,
    /// The copy's height in dp: a fixed row's, or that of the last copy.
    height: Signal<f32>,
    /// What the copy covers at the viewport's start, in dp. 0 in a list without headers.
    cover: Signal<f32>,
}

impl Sticky {
    /// Rows are `row_height` dp tall, or estimated so.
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

    pub(super) fn cover(self) -> Signal<f32> {
        self.cover
    }

    /// Returns a box that holds the rows in `body` and the strip over them.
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
        // The rows beside the copy still take touches.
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
            // The copy never reaches below the next header's top.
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

/// The header to copy at `offset`: the last one whose row starts above it, unless another starts
/// exactly there. The viewport itself starts at `top`, above `offset` by the height of the bars.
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

/// What the copy is built with.
pub(crate) struct Copied {
    strip: ElementId,
    /// Which header is copied. A signal that is written on a change, since a memo would allocate on
    /// each frame of a scroll.
    copied: Signal<Option<Shown>>,
    headers: Memo<Vec<u32>>,
    shown: Signal<f32>,
    inset: Inset,
    place: Place,
    height: Signal<f32>,
}

impl Copied {
    /// Builds the copy, keyed as the rows are. While part of the header's own row shows, the copy
    /// is hidden from screen readers and the keyboard.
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
        // Made after the rows' own effect, which moves a measured list with its items.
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

/// Writes the copy's height to `height`, and to a measured `list`.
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
