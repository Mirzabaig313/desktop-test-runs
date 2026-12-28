//! The content inset: room at the ends of a scroll view's content for bars that float over it.

use framebind_core::{Signal, View, inherited, provide};

use super::finite;

/// The room a scroll view keeps at each end of its content for bars that lie over it
/// ([`ScrollView::content_inset`](crate::ScrollView::content_inset)). `start` is the top, or the
/// left of a horizontal view.
///
/// UIKit calls it `contentInset`, Compose `contentPadding`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContentInset {
    start: f32,
    end: f32,
}

impl ContentInset {
    /// No room.
    pub const ZERO: ContentInset = ContentInset {
        start: 0.0,
        end: 0.0,
    };

    /// In dp. Values that are not finite or negative count as 0.
    #[must_use]
    pub fn new(start: f32, end: f32) -> ContentInset {
        ContentInset {
            start: finite(start).max(0.0),
            end: finite(end).max(0.0),
        }
    }

    /// The room at the start, in dp.
    #[must_use]
    pub fn start(self) -> f32 {
        self.start
    }

    /// The room at the end, in dp.
    #[must_use]
    pub fn end(self) -> f32 {
        self.end
    }
}

/// The type is the key that `inherited` finds.
struct BarsInset(Signal<ContentInset>);

/// Gives `inset` to every scroll view, list and grid with `under_bars`
/// ([`ScrollView::under_bars`](crate::ScrollView::under_bars)) inside the view that `make` returns.
/// Use it where the bars are laid over the pages.
///
/// The views follow `inset` as it changes. An inner `bars_inset` replaces an outer one. Make the
/// view inside `make`, as with [`provide`].
pub fn bars_inset<V: View>(inset: Signal<ContentInset>, make: impl FnOnce() -> V) -> impl View {
    provide(BarsInset(inset), make)
}

/// Where a view's inset comes from.
#[derive(Clone, Copy, Default)]
pub(crate) enum InsetSource {
    #[default]
    None,
    Own(Signal<ContentInset>),
    /// From the nearest [`bars_inset`] when the view is built.
    Bars,
}

impl InsetSource {
    /// Call it where the view is built.
    pub(crate) fn resolve(self) -> Inset {
        match self {
            InsetSource::None => Inset(None),
            InsetSource::Own(s) => Inset(Some(s)),
            InsetSource::Bars => Inset(inherited::<BarsInset>().map(|found| found.0)),
        }
    }
}

/// A view's inset once it is built. A view without one has no signal for it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Inset(Option<Signal<ContentInset>>);

impl Inset {
    /// Tracked. [`ContentInset::ZERO`] without an inset or once its signal is gone.
    pub(crate) fn get(self) -> ContentInset {
        self.0
            .and_then(|s| s.try_get())
            .unwrap_or(ContentInset::ZERO)
    }

    pub(crate) fn is_set(self) -> bool {
        self.0.is_some()
    }

    /// The same inset for a view built inside this one.
    pub(crate) fn source(self) -> InsetSource {
        self.0.map_or(InsetSource::None, InsetSource::Own)
    }
}
