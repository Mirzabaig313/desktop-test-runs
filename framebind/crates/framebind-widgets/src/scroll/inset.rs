//! The content inset: room at the start and the end of a scroll view's content for bars that
//! float over it (design 10.2; glass pass task 5a), so the content draws under the bars to the
//! window's edge and its first and last rows come to rest clear of them.

use framebind_core::{Signal, View, inherited, provide};

/// The room a scroll view keeps at each end of its content for bars that lie over it, in dp
/// along its axis: `start` is the top (the left of a horizontal view), `end` the bottom (its
/// right). See [`ScrollView::content_inset`](crate::ScrollView::content_inset).
///
/// UIKit calls it `contentInset`, Compose `contentPadding`. Not finite or negative: 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContentInset {
    start: f32,
    end: f32,
}

impl ContentInset {
    /// No room: the content's ends rest at the viewport's ends.
    pub const ZERO: ContentInset = ContentInset {
        start: 0.0,
        end: 0.0,
    };

    /// `start` dp at the start (a top bar's height) and `end` dp at the end (a bottom bar's).
    /// Not finite or negative: 0.
    #[must_use]
    pub fn new(start: f32, end: f32) -> ContentInset {
        ContentInset {
            start: valid(start),
            end: valid(end),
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

fn valid(dp: f32) -> f32 {
    if dp.is_finite() { dp.max(0.0) } else { 0.0 }
}

/// The inset [`bars_inset`] gives the views inside it. The type is the key `inherited` finds.
struct BarsInset(Signal<ContentInset>);

/// The view `make` returns, in which every [`ScrollView::under_bars`](crate::ScrollView::under_bars)
/// and [`VirtualList::under_bars`](crate::VirtualList::under_bars) takes `inset` as its content
/// inset: the place that lays the bars over the pages says once how much room they take, and
/// the pages' scroll views follow it, however deep. A `bars_inset` inside another hides the
/// outer one from its own view.
///
/// `inset` is read where it is used, so a write (the keyboard came up and the bar went, the bar
/// got taller) moves every such view. Make the view inside `make`, as with
/// [`provide`].
pub fn bars_inset<V: View>(inset: Signal<ContentInset>, make: impl FnOnce() -> V) -> impl View {
    provide(BarsInset(inset), make)
}

/// Where a view's inset comes from, as its builder says.
#[derive(Clone, Copy, Default)]
pub(crate) enum InsetSource {
    /// None: [`ContentInset::ZERO`].
    #[default]
    None,
    /// The view's own.
    Own(Signal<ContentInset>),
    /// The nearest [`bars_inset`]'s, found when the view is built; none outside one.
    Bars,
}

impl InsetSource {
    /// The inset to follow, read where the view is built.
    pub(crate) fn resolve(self) -> Inset {
        match self {
            InsetSource::None => Inset(None),
            InsetSource::Own(s) => Inset(Some(s)),
            InsetSource::Bars => Inset(inherited::<BarsInset>().map(|found| found.0)),
        }
    }
}

/// A view's inset once built: a signal to follow, or none (no signal is made for a view with
/// no inset, so it costs nothing).
#[derive(Clone, Copy, Default)]
pub(crate) struct Inset(Option<Signal<ContentInset>>);

impl Inset {
    /// The inset now, tracked; [`ContentInset::ZERO`] with none, or once its signal is gone.
    pub(crate) fn get(self) -> ContentInset {
        self.0
            .and_then(|s| s.try_get())
            .unwrap_or(ContentInset::ZERO)
    }

    /// Whether the view follows an inset at all.
    pub(crate) fn is_set(self) -> bool {
        self.0.is_some()
    }

    /// The source that gives this inset again, for a view built inside another (a list's).
    pub(crate) fn source(self) -> InsetSource {
        self.0.map_or(InsetSource::None, InsetSource::Own)
    }
}
