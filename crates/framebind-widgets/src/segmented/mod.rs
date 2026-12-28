//! The segmented control: a few equal segments, one of them chosen.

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

/// The most segments a [`segmented`] control shows. It leaves out any past this number: use a menu
/// or a list for more choices.
pub const MAX_SEGMENTS: usize = 6;

/// The track and the labels together.
const DISABLED_OPACITY: f32 = 0.5;

/// In dp, at every density.
const ICON_DP: f32 = 16.0;

type Reader<T> = Rc<dyn Fn() -> T>;

/// Shared by the segments.
type ChangeHandler = Rc<RefCell<Box<dyn FnMut(usize)>>>;

/// A choice of a [`segmented`] control: see [`segment`].
#[derive(Clone)]
#[must_use]
pub struct Segment {
    label: Reader<String>,
    icon: Option<IconData>,
    icon_only: bool,
}

/// One choice of a [`segmented`] control. `label` is its text and its name for screen readers.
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

    /// Draws only the [`icon`](Segment::icon), if there is one. The label is still the segment's
    /// name for screen readers.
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

/// A row of equal segments, one of them chosen, with a thumb that slides to a new choice. It fills
/// the width its parent gives it.
///
/// It keeps no state: [`Segmented::selected`] reads the app's choice, and [`Segmented::on_change`]
/// writes it. Without `on_change` the segments are disabled.
///
/// Screen readers get a radio group with the name [`Segmented::label`], and each segment as a radio
/// with its position. The control is one Tab stop, entered at the chosen segment or else at the
/// first. The arrow keys move between the segments, and Enter or Space chooses one.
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
    /// The index of the chosen segment. An index past the last segment chooses none, and so does
    /// leaving this out.
    pub fn selected(mut self, f: impl Fn() -> usize + 'static) -> Self {
        self.selected = Rc::new(f);
        self
    }

    /// Called with the index of a segment on a tap, a screen reader's click, Enter or Space. Not
    /// called for the segment that is already chosen.
    pub fn on_change(mut self, f: impl FnMut(usize) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// The name of the control for screen readers, such as "Theme".
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Enabled while `enabled` reads true. A disabled control ignores all input and is drawn at
    /// half opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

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

    /// The chosen segment has the thumb under it instead.
    fn shows_hover(&self) -> bool {
        !self.is_chosen() && self.shared.is_usable()
    }

    fn strength(&self) -> f32 {
        self.hover.strength(self.shows_hover())
    }

    fn label_color(&self) -> Rgba {
        let colors = self.shared.source.get().colors;
        if self.is_chosen() {
            return colors.on_surface;
        }
        let rest = Some(colors.on_segment_track);
        blended(rest, colors.on_surface, self.strength()).unwrap_or(colors.on_surface)
    }
}

/// The label, hidden from screen readers since the segment already has its name.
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
