//! The segmented control: a few equal segments, one of them chosen, with a thumb that slides
//! to the choice. [`segmented`] builds it from [`segment`]s.

mod thumb;

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, EnabledValue, IconData, Justify,
    LayoutStyle, Rgba, Role, Semantics, View, Visual,
};

use crate::TextValue;
use crate::containers::hidden;
use crate::focus_ring::focus_ring;
use crate::hover::{Hover, blended};
use crate::look::{ThemeSource, theme_source};
use crate::theme::{SPACE, TypeRole};

/// The most segments a [`segmented`] control shows. Items past it are ignored: more than six
/// choices belong in a menu or a list.
pub const MAX_SEGMENTS: usize = 6;

/// A disabled control's opacity, track and labels together.
const DISABLED_OPACITY: f32 = 0.5;

/// The side of a segment's icon, in dp. An icon is drawn at the size its caller picks, so it
/// does not follow the density.
const ICON_DP: f32 = 16.0;

type Reader<T> = Rc<dyn Fn() -> T>;

/// The app's change handler, shared by the segments.
type ChangeHandler = Rc<RefCell<Box<dyn FnMut(usize)>>>;

/// One choice of a [`segmented`] control: a label, and optionally an icon. See [`segment`].
#[derive(Clone)]
#[must_use]
pub struct Segment {
    label: Reader<String>,
    icon: Option<IconData>,
    icon_only: bool,
}

/// A segment named `label`. The label is what a screen reader says, and what the segment shows
/// unless [`Segment::icon_only`] is set.
pub fn segment(label: impl Into<TextValue>) -> Segment {
    Segment {
        label: label.into().into_reader(),
        icon: None,
        icon_only: false,
    }
}

impl Segment {
    /// Draws `icon` before the label.
    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Draws the icon alone; the label stays the segment's name for accessibility services.
    /// Without an [`icon`](Segment::icon) the label is drawn.
    pub fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }
}

/// A segmented control: see [`segmented`].
#[must_use]
pub struct Segmented {
    segments: Vec<Segment>,
    selected: Reader<usize>,
    on_change: Option<Box<dyn FnMut(usize)>>,
    label: Option<Reader<String>>,
    enabled: Option<EnabledValue>,
}

/// A row of equal-width segments with one chosen and a thumb under it that slides to a new
/// choice (a spring, or 120 ms without overshoot while
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) is true). At most
/// [`MAX_SEGMENTS`] are shown. It fills the width its parent gives it, and its height follows
/// the look's [`SegmentedStyle`](crate::SegmentedStyle), taller where the text needs it.
///
/// It keeps no choice of its own: [`Segmented::selected`] gives the index and
/// [`Segmented::on_change`] is where the app writes a new one. Without `selected` no segment is
/// chosen and no thumb is drawn; without `on_change` the segments are disabled.
///
/// To accessibility services it is a radio group named by [`Segmented::label`], with the number of
/// segments, holding one radio per segment, each marked chosen or not and with its position in the
/// set. The segments are one Tab stop (a focus group): Tab enters at the chosen segment, or at the
/// first when none is chosen, and leaves in one step. The arrow keys move between the segments and
/// stop at the ends, and Enter or Space chooses the one that has the focus.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{segment, segmented};
///
/// fn app() -> impl View {
///     let range = signal(0_usize);
///     segmented([segment("Day"), segment("Week"), segment("Month")])
///         .label("Range")
///         .selected(move || range.get())
///         .on_change(move |index| range.set(index))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn segmented(items: impl IntoIterator<Item = Segment>) -> Segmented {
    Segmented {
        segments: items.into_iter().take(MAX_SEGMENTS).collect(),
        selected: Rc::new(|| usize::MAX),
        on_change: None,
        label: None,
        enabled: None,
    }
}

impl Segmented {
    /// The index of the chosen segment, following what `f` reads. An index past the last
    /// segment chooses none.
    pub fn selected(mut self, f: impl Fn() -> usize + 'static) -> Self {
        self.selected = Rc::new(f);
        self
    }

    /// Called with the index of a segment that is tapped, clicked by a screen reader, or
    /// activated with Enter or Space. It is not called for the chosen segment.
    pub fn on_change(mut self, f: impl FnMut(usize) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// The name of the whole control for accessibility services ("Theme").
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Enabled while `enabled` reads true; always enabled without it, given an
    /// [`on_change`](Segmented::on_change). As [`Button::enabled`](crate::Button::enabled): while
    /// it is false a touch, Enter and Space and an accessibility click do nothing, and the control
    /// is drawn at half opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

/// What every segment of one control shares.
#[derive(Clone)]
struct Shared {
    count: usize,
    selected: Reader<usize>,
    on_change: Option<ChangeHandler>,
    enabled: Option<EnabledValue>,
    source: ThemeSource,
}

impl Shared {
    fn is_usable(&self) -> bool {
        self.on_change.is_some() && self.enabled.is_none_or(EnabledValue::get)
    }
}

impl View for Segmented {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Segmented {
            segments,
            selected,
            on_change,
            label,
            enabled,
        } = self;
        let shared = Shared {
            count: segments.len(),
            selected,
            on_change: on_change.map(|f| Rc::new(RefCell::new(f))),
            enabled,
            source: theme_source(cx),
        };
        let root = cx.element();
        let mut children = vec![thumb::canvas(cx, &shared)];
        for (index, item) in segments.into_iter().enumerate() {
            children.push(build_segment(cx, &shared, index, item));
        }
        cx.set_children(root, &children);
        cx.set_focus_group(root, true);
        bind_track(cx, root, &shared);
        let (name, count) = (label.unwrap_or_else(|| Rc::new(String::new)), shared.count);
        cx.bind_semantics(root, move || Semantics {
            role: Role::RadioGroup,
            label: Some(name()),
            set_size: Some(count),
            ..Semantics::default()
        });
        root
    }
}

/// The track: the sunken fill with its line, a row that pads its segments by the thumb's inset.
fn bind_track(cx: &mut BuildCx, root: ElementId, shared: &Shared) {
    let (source, usable) = (shared.source, shared.clone());
    cx.bind_layout(root, move || {
        let style = source.get().controls.segmented;
        LayoutStyle {
            direction: Direction::Row,
            padding: Edges::all(style.padding()),
            gap: style.gap,
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(root, move || {
        let theme = source.get();
        let style = theme.controls.segmented;
        let radius = thumb::radii(&theme).0;
        Visual::default()
            .background(theme.colors.segment_track)
            .border(
                style
                    .track_line
                    .map(|(width, role)| (width, theme.colors.get(role))),
            )
            .radii([radius; 4])
            .opacity(if usable.is_usable() {
                1.0
            } else {
                DISABLED_OPACITY
            })
    });
}

/// One segment: its icon and label in a row, the focus ring around it, its hover while it is not
/// chosen, and the tap that chooses it.
fn build_segment(cx: &mut BuildCx, shared: &Shared, index: usize, item: Segment) -> ElementId {
    let Segment {
        label,
        icon,
        icon_only,
    } = item;
    let seg = cx.element();
    let lit = Lit {
        shared: shared.clone(),
        index,
        hover: Hover::new(),
    };
    let mut parts = Vec::new();
    if let Some(icon) = icon {
        let glyph_lit = lit.clone();
        let glyph = cx.icon(icon, ICON_DP, move || glyph_lit.label_color());
        cx.bind_semantics(glyph, hidden);
        parts.push(glyph);
    }
    if icon.is_none() || !icon_only {
        parts.push(label_text(cx, &lit, &label));
    }
    cx.set_children(seg, &parts);
    let shown = lit.clone();
    lit.hover.follow_while(cx, seg, move || shown.shows_hover());
    bind_segment_look(cx, seg, lit);
    wire_input(cx, seg, shared, index);
    let (selected, usable) = (Rc::clone(&shared.selected), shared.clone());
    cx.bind_semantics(seg, move || Semantics {
        role: Role::Radio,
        label: Some(label()),
        toggled: Some(selected() == index),
        position: Some(index),
        disabled: !usable.is_usable(),
        ..Semantics::default()
    });
    seg
}

/// What one segment's colours follow: the choice, and the pointer over it.
#[derive(Clone)]
struct Lit {
    shared: Shared,
    index: usize,
    hover: Hover,
}

impl Lit {
    fn is_chosen(&self) -> bool {
        (self.shared.selected)() == self.index
    }

    /// Whether the pointer shows on the segment: never while it is chosen, as the thumb under it is
    /// its look.
    fn shows_hover(&self) -> bool {
        !self.is_chosen() && self.shared.is_usable()
    }

    /// How strongly the segment shows the pointer.
    fn strength(&self) -> f32 {
        self.hover.strength(self.shows_hover())
    }

    /// The colour of a label or an icon: the thumb's own for the chosen segment; the track's for
    /// the others, and the text colour under the pointer.
    fn label_color(&self) -> Rgba {
        let colors = self.shared.source.get().colors;
        if self.is_chosen() {
            return colors.on_surface;
        }
        let rest = Some(colors.on_segment_track);
        blended(rest, colors.on_surface, self.strength()).unwrap_or(colors.on_surface)
    }
}

/// The label: one line in the label type, bolder while chosen where the look says so. Its
/// semantics are hidden, as the segment's own name says it.
fn label_text(cx: &mut BuildCx, lit: &Lit, label: &Reader<String>) -> ElementId {
    let (lit, read) = (lit.clone(), Rc::clone(label));
    let text = cx.text(
        move || read(),
        move || {
            let theme = lit.shared.source.get();
            let chosen = lit.is_chosen();
            let mut style = theme.type_scale.get(TypeRole::Label);
            if let (true, Some(weight)) = (chosen, theme.controls.segmented.selected_weight) {
                style = style.with_weight(weight);
            }
            (
                style.text_style().with_max_lines(Some(1)),
                lit.label_color(),
            )
        },
    );
    cx.bind_semantics(text, hidden);
    text
}

/// A segment's layout (equal share of the row, as tall as the thumb), its hover fill and focus ring
/// in the thumb's shape, and the hit area that reaches the look's target.
fn bind_segment_look(cx: &mut BuildCx, seg: ElementId, lit: Lit) {
    let source = lit.shared.source;
    cx.bind_layout(seg, move || {
        let style = source.get().controls.segmented;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            justify: Justify::Center,
            gap: SPACE.s,
            padding: Edges {
                start: style.label_padding,
                end: style.label_padding,
                ..Edges::ZERO
            },
            grow: 1.0,
            basis: Dimension::Dp(0.0),
            min_width: Dimension::Dp(0.0),
            min_height: Dimension::Dp(style.thumb_height()),
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(seg, move || {
        let theme = source.get();
        let visual = Visual::default()
            .background(blended(None, theme.colors.hover, lit.strength()))
            .radii([thumb::radii(&theme).1; 4]);
        focus_ring(visual, &theme, theme.colors.segment_track)
    });
    cx.bind_hit_outset(seg, move || {
        let controls = source.get().controls;
        let reach = (controls.tap_height() - controls.segmented.thumb_height()) / 2.0;
        Edges {
            top: reach.max(0.0),
            bottom: reach.max(0.0),
            ..Edges::ZERO
        }
    });
}

/// The tap that chooses the segment, gated by the enabled value.
fn wire_input(cx: &mut BuildCx, seg: ElementId, shared: &Shared, index: usize) {
    if let Some(value) = shared.enabled {
        cx.bind_enabled(seg, value);
    }
    let Some(on_change) = shared.on_change.clone() else {
        return;
    };
    let selected = Rc::clone(&shared.selected);
    cx.on_tap(seg, move || {
        if selected() != index {
            (on_change.borrow_mut())(index);
        }
    });
}
