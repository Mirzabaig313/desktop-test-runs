//! Row, column, card, spacer and divider, and the [`Children`] they take.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, FlexWrap, Justify, LayoutStyle,
    Offsets, Position, Role, Semantics, ShadowStyle, View, Visual,
};

use crate::look::{ThemeSource, theme_source};
use crate::material::{MaterialRole, Surface};
use crate::theme::{ColorRole, SPACE, Theme};

/// A group of views, built in order: a tuple of 1 to 12 views of any type, or a `Vec` of one type.
/// For more children, nest a [`column()`] or a [`row()`], or use a `Vec<Box<dyn View>>`.
pub trait Children {
    /// Builds every view, in order, and returns their root elements.
    fn build_all(self, cx: &mut BuildCx) -> Vec<ElementId>;
}

impl<V: View> Children for Vec<V> {
    fn build_all(self, cx: &mut BuildCx) -> Vec<ElementId> {
        self.into_iter().map(|v| v.build(cx)).collect()
    }
}

macro_rules! tuple_children {
    ($($name:ident),+) => {
        impl<$($name: View),+> Children for ($($name,)+) {
            #[expect(
                non_snake_case,
                reason = "the tuple's values are named after its type parameters"
            )]
            fn build_all(self, cx: &mut BuildCx) -> Vec<ElementId> {
                let ($($name,)+) = self;
                vec![$($name.build(cx)),+]
            }
        }
    };
}

tuple_children!(A);
tuple_children!(A, B);
tuple_children!(A, B, C);
tuple_children!(A, B, C, D);
tuple_children!(A, B, C, D, E);
tuple_children!(A, B, C, D, E, F);
tuple_children!(A, B, C, D, E, F, G);
tuple_children!(A, B, C, D, E, F, G, H);
tuple_children!(A, B, C, D, E, F, G, H, I);
tuple_children!(A, B, C, D, E, F, G, H, I, J);
tuple_children!(A, B, C, D, E, F, G, H, I, J, K);
tuple_children!(A, B, C, D, E, F, G, H, I, J, K, L);

/// The visual of a sheet that floats over a screen, such as a selection menu. Call it inside a
/// binding.
pub(crate) fn raised_sheet(source: ThemeSource) -> Visual {
    let theme = source.get();
    let sheet = source.surface(&theme, MaterialRole::Sheet);
    theme.levels.raised.visual(&theme.colors, sheet)
}

/// A layout that fills the parent's box: absolute, with every edge at 0.
pub(crate) fn fill_parent() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(0.0),
            end: Some(0.0),
            bottom: Some(0.0),
            start: Some(0.0),
        },
        ..LayoutStyle::default()
    }
}

type BuildChildren = Box<dyn FnOnce(&mut BuildCx) -> Vec<ElementId>>;

/// A flex box: [`row`], [`column`](fn@column) and [`card`].
#[must_use]
pub struct Flex {
    direction: Direction,
    gap: f32,
    padding: Edges,
    align: Align,
    justify: Justify,
    wrap: FlexWrap,
    grow: f32,
    width: Dimension,
    min_width: Dimension,
    max_width: Dimension,
    /// Overrides the parent's alignment.
    align_self: Option<Align>,
    aspect_ratio: Option<f32>,
    background: Option<ColorRole>,
    material: Option<MaterialRole>,
    radius: f32,
    shadow: bool,
    /// Built by [`card`]: takes its material and level from the look.
    card: bool,
    safe_area: bool,
    children: BuildChildren,
}

impl Flex {
    fn new<C: Children + 'static>(direction: Direction, c: C) -> Flex {
        Flex {
            direction,
            gap: 0.0,
            padding: Edges::ZERO,
            align: Align::Stretch,
            justify: Justify::Start,
            wrap: FlexWrap::NoWrap,
            grow: 0.0,
            width: Dimension::Auto,
            min_width: Dimension::Auto,
            max_width: Dimension::Auto,
            align_self: None,
            aspect_ratio: None,
            background: None,
            material: None,
            radius: 0.0,
            shadow: false,
            card: false,
            safe_area: false,
            children: Box::new(move |cx| c.build_all(cx)),
        }
    }

    /// Space between children, in dp.
    pub fn gap(mut self, dp: f32) -> Self {
        self.gap = dp;
        self
    }

    /// Padding on all sides, in dp.
    pub fn padding(mut self, dp: f32) -> Self {
        self.padding = Edges::all(dp);
        self
    }

    /// Padding `horizontal` dp on the left and right and `vertical` dp on the top and bottom.
    pub fn padding_xy(mut self, horizontal: f32, vertical: f32) -> Self {
        self.padding = Edges {
            top: vertical,
            end: horizontal,
            bottom: vertical,
            start: horizontal,
        };
        self
    }

    /// Cross-axis alignment of the children.
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }

    /// Main-axis distribution of the children.
    pub fn justify(mut self, j: Justify) -> Self {
        self.justify = j;
        self
    }

    /// Lets a [`row`]'s children wrap onto more lines when they do not fit its width.
    ///
    /// The [`gap`](Self::gap) also applies between lines, and [`align`](Self::align) and
    /// [`justify`](Self::justify) work within each line. A child wider than the row gets its own
    /// line. This does nothing on a [`column`](fn@column).
    pub fn wrap(mut self) -> Self {
        self.wrap = FlexWrap::Wrap;
        self
    }

    /// Share of the parent's free space this box takes on the parent's main axis.
    pub fn grow(mut self, g: f32) -> Self {
        self.grow = g;
        self
    }

    /// The box's width in dp, its padding included. A parent narrower than that makes a box in a
    /// [`row`] smaller; in a [`column`](fn@column) the box runs over its edge, so
    /// [`max_width`](Self::max_width) or [`centered`](Self::centered) fits a page better.
    ///
    /// Here and in the other widths, a value that is negative or not finite sets no width.
    pub fn width(mut self, dp: f32) -> Self {
        self.width = side(dp);
        self
    }

    /// The least width of the box in dp. It wins over a smaller [`max_width`](Self::max_width).
    pub fn min_width(mut self, dp: f32) -> Self {
        self.min_width = side(dp);
        self
    }

    /// The largest width of the box in dp. A box that reaches it in a wider
    /// [`column`](fn@column) stays at the column's left edge. [`centered`](Self::centered) puts it
    /// in the middle.
    pub fn max_width(mut self, dp: f32) -> Self {
        self.max_width = side(dp);
        self
    }

    /// Fills the width of the [`column`](fn@column) around it up to `max_width` dp, and stands in
    /// the middle of a wider one. A page of text stays readable in a wide window with it. A
    /// [`min_width`](Self::min_width) larger than the column makes it run over both edges.
    ///
    /// ```
    /// use framebind_core::View;
    /// use framebind_widgets::{SPACE, column, text};
    ///
    /// fn page() -> impl View {
    ///     column((column((text("A long text"),)).padding(SPACE.l).centered(640.0),)).grow(1.0)
    /// }
    /// # framebind_test::TestApp::new(page);
    /// ```
    pub fn centered(mut self, max_width: f32) -> Self {
        self.width = Dimension::Percent(100.0);
        self.max_width = side(max_width);
        self.align_self = Some(Align::Center);
        self
    }

    /// Sizes the box by `ratio`, its width over its height (`16.0 / 9.0`). When the layout sets one
    /// side, the other follows. The box is then not stretched across its parent.
    ///
    /// A ratio that is not finite or not above 0 is ignored. See
    /// [`LayoutStyle::aspect_ratio`](framebind_core::LayoutStyle::aspect_ratio).
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = Some(ratio);
        self
    }

    /// Fills the box with a theme colour.
    pub fn background(mut self, role: ColorRole) -> Self {
        self.background = Some(role);
        self
    }

    /// Fills the box with the look's material for `role`, a solid fill or glass. It overrides
    /// [`background`](Self::background).
    pub fn material(mut self, role: MaterialRole) -> Self {
        self.material = Some(role);
        self
    }

    /// Corner radius in dp. Use the [`RADIUS`](crate::RADIUS) tokens.
    pub fn radius(mut self, dp: f32) -> Self {
        self.radius = dp;
        self
    }

    /// Adds the shadow of the theme's raised level ([`Levels::raised`](crate::Levels::raised)). A
    /// look whose raised level has no shadow draws none.
    pub fn shadow(mut self) -> Self {
        self.shadow = true;
        self
    }

    /// Adds the space that the system bars and the keyboard cover to the box's
    /// [`padding`](Self::padding), and follows it as it changes. A [`background`](Self::background)
    /// still fills the part under the bars.
    ///
    /// Use it once, at the app's root: a nested box with it would add the same space again.
    pub fn safe_area(mut self) -> Self {
        self.safe_area = true;
        self
    }
}

/// A length that the layout would turn into 0 sets nothing.
fn side(dp: f32) -> Dimension {
    if dp.is_finite() && dp >= 0.0 {
        Dimension::Dp(dp)
    } else {
        Dimension::Auto
    }
}

impl View for Flex {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let source = theme_source(cx);
        let root = cx.element();
        let kids = (self.children)(cx);
        cx.set_children(root, &kids);
        let layout = LayoutStyle {
            direction: self.direction,
            gap: self.gap,
            padding: self.padding,
            align_items: self.align,
            justify: self.justify,
            wrap: self.wrap,
            grow: self.grow,
            width: self.width,
            min_width: self.min_width,
            max_width: self.max_width,
            align_self: self.align_self,
            aspect_ratio: self.aspect_ratio,
            ..LayoutStyle::default()
        };
        // Read only when asked for: other boxes need no new layout when the bars change.
        let area = self.safe_area.then(|| cx.env().safe_area);
        cx.bind_layout(root, move || match area {
            Some(area) => LayoutStyle {
                padding: add_edges(layout.padding, area.get()),
                ..layout
            },
            None => layout,
        });
        let (background, material) = (self.background, self.material);
        let (radius, has_shadow) = (self.radius, self.shadow);
        if self.card {
            cx.bind_visual(root, move || {
                let explicit = Explicit {
                    background,
                    material,
                    radius,
                    shadow: raised_shadow(&source.get(), has_shadow),
                };
                card_visual(source, explicit)
            });
        } else if background.is_some() || material.is_some() || radius > 0.0 || has_shadow {
            cx.bind_visual(root, move || {
                let surface = surface_of(source, &source.get(), background, material);
                let shape = Visual::default()
                    .radii([radius; 4])
                    .shadow(raised_shadow(&source.get(), has_shadow));
                surface.on(shape, surface.border())
            });
        }
        root
    }
}

/// What the caller set on a card. It wins over the look.
struct Explicit {
    background: Option<ColorRole>,
    material: Option<MaterialRole>,
    /// 0 when unset.
    radius: f32,
    shadow: Option<ShadowStyle>,
}

/// The look's card material and level, with the caller's options in their place where set.
fn card_visual(source: ThemeSource, explicit: Explicit) -> Visual {
    let theme = source.get();
    let level = theme.levels.card;
    let material = explicit
        .material
        .or(explicit.background.is_none().then_some(MaterialRole::Card));
    let surface = surface_of(source, &theme, explicit.background, material);
    let mut visual = level.visual(&theme.colors, surface);
    if explicit.radius > 0.0 {
        visual = visual.radii([explicit.radius; 4]);
    }
    match explicit.shadow {
        Some(shadow) => visual.shadow(shadow),
        None => visual,
    }
}

fn raised_shadow(theme: &Theme, has_shadow: bool) -> Option<ShadowStyle> {
    if has_shadow {
        theme.levels.raised.shadow
    } else {
        None
    }
}

/// The material when there is one, else the background.
fn surface_of(
    source: ThemeSource,
    theme: &Theme,
    background: Option<ColorRole>,
    material: Option<MaterialRole>,
) -> Surface {
    match material {
        Some(role) => source.surface(theme, role),
        None => Surface::fill(background.map(|role| theme.colors.get(role))),
    }
}

fn add_edges(a: Edges, b: Edges) -> Edges {
    Edges {
        top: a.top + b.top,
        end: a.end + b.end,
        bottom: a.bottom + b.bottom,
        start: a.start + b.start,
    }
}

/// Children side by side.
pub fn row<C: Children + 'static>(c: C) -> Flex {
    Flex::new(Direction::Row, c)
}

/// Children stacked top to bottom.
///
/// ```
/// use framebind_core::View;
/// use framebind_widgets::{ColorRole, SPACE, button, column, row, spacer, text};
///
/// /// A title over a row with a button at each end.
/// fn app() -> impl View {
///     column((
///         text("Delete this note?"),
///         row((button("Keep"), spacer(), button("Delete"))).gap(SPACE.s),
///     ))
///     .gap(SPACE.m)
///     .padding(SPACE.l)
///     .background(ColorRole::Surface)
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn column<C: Children + 'static>(c: C) -> Flex {
    Flex::new(Direction::Column, c)
}

/// A card: children in a column on the look's card surface, padded by [`SPACE.l`](SPACE) and
/// [`SPACE.s`](SPACE) apart. [`Flex::background`], [`Flex::material`], [`Flex::radius`] and
/// [`Flex::shadow`] replace the look's.
pub fn card<C: Children + 'static>(c: C) -> Flex {
    let mut card = column(c).padding(SPACE.l).gap(SPACE.s);
    card.card = true;
    card
}

/// Semantics of an element that screen readers skip.
pub(crate) fn hidden() -> Semantics {
    Semantics {
        hidden: true,
        ..Semantics::default()
    }
}

/// Makes `e` an image with the name `label`, or hides it from screen readers without one.
pub(crate) fn name_image(cx: &mut BuildCx, e: ElementId, label: Option<Rc<dyn Fn() -> String>>) {
    match label {
        Some(label) => cx.bind_semantics(e, move || Semantics {
            role: Role::Image,
            label: Some(label()),
            ..Semantics::default()
        }),
        None => cx.bind_semantics(e, hidden),
    }
}

/// Empty space that takes what the siblings leave. Screen readers skip it.
pub fn spacer() -> impl View {
    |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        });
        cx.bind_semantics(e, hidden);
        e
    }
}

/// A horizontal line in the `Separator` colour, as thick as `Controls::separator_width`. Screen
/// readers skip it.
pub fn divider() -> impl View {
    |cx: &mut BuildCx| {
        let source = theme_source(cx);
        let e = cx.element();
        cx.bind_semantics(e, hidden);
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(source.get().controls.separator_width),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, move || {
            Visual::default().background(source.get().colors.separator)
        });
        e
    }
}
