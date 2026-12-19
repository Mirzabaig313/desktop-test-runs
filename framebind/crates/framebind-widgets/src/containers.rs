//! Row, column, card, spacer, divider, and the [`Children`] they take.

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, FlexWrap, Justify, LayoutStyle,
    Offsets, Position, Rgba, Semantics, ShadowStyle, View, Visual,
};

use crate::look::theme_source;
use crate::material::MaterialRole;
use crate::theme::{ColorRole, SPACE, Theme};

/// A group of views, built in order: a tuple of 1 to 12 views, of any types, or a `Vec` of
/// one view type. More children go in a nested [`column()`] or [`row()`], or in a
/// `Vec<Box<dyn View>>`, which holds views of different types.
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

/// The default look's shadow for a raised surface that has no level of its own, the one
/// [`Flex::shadow`] draws under the default look (its raised level's): the menu's (E2), 6 dp down
/// with a Gaussian sigma of 10 dp, zinc 950 at 0.10 in the light theme and black at 0.50 in the
/// dark one. A card has a line and no shadow; a menu, a snackbar and a dialog take their shadow
/// from [`Theme::levels`]. Call it inside a binding that reads `Env.dark`.
pub fn raised_shadow_style(dark: bool) -> ShadowStyle {
    crate::soft::menu_shadow(dark)
}

/// The look of a raised sheet that floats over a screen (a row's context sheet, a field's
/// selection menu): the look's sheet material and its raised level. Call it inside a binding
/// that reads the theme source.
pub(crate) fn raised_sheet(theme: &Theme) -> Visual {
    let (fill, border) = theme.materials.sheet.paint(&theme.colors);
    theme
        .levels
        .raised
        .visual(&theme.colors, Some(fill), border)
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
pub struct Flex {
    direction: Direction,
    gap: f32,
    padding: Edges,
    align: Align,
    justify: Justify,
    wrap: FlexWrap,
    grow: f32,
    aspect_ratio: Option<f32>,
    background: Option<ColorRole>,
    material: Option<MaterialRole>,
    radius: f32,
    shadow: bool,
    /// Set by [`card`]: the card's material and level, read from the look.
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

    /// Lets a [`row`]'s children wrap onto further lines when they do not fit its width, in
    /// order, as words do. The [`gap`](Self::gap) applies between the children on a line and
    /// between lines; each line is as tall as its tallest child, and [`align`](Self::align)
    /// and [`justify`](Self::justify) place the children within their own line. The row grows
    /// as tall as its lines, so what follows it moves down. A child wider than the row has a
    /// line of its own. A [`column`](fn@column) does not wrap: this does nothing there.
    pub fn wrap(mut self) -> Self {
        self.wrap = FlexWrap::Wrap;
        self
    }

    /// Share of the parent's free space this box takes on the parent's main axis.
    pub fn grow(mut self, g: f32) -> Self {
        self.grow = g;
        self
    }

    /// Sizes the box by `ratio`, its width over its height (`16.0 / 9.0` for a 16:9 box): when
    /// one side is set by the layout (the width a column stretches it to, the width a row
    /// grows it to), the other follows. A box with a ratio is not stretched across its
    /// parent's cross axis: that side follows the ratio too. A ratio that is not finite or
    /// not above 0 is ignored. See
    /// [`LayoutStyle::aspect_ratio`](framebind_core::LayoutStyle::aspect_ratio) for the whole rule.
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = Some(ratio);
        self
    }

    /// Fills the box with a theme color.
    pub fn background(mut self, role: ColorRole) -> Self {
        self.background = Some(role);
        self
    }

    /// Makes the box of what the look makes `role` of: a solid fill, or a glass's fallback fill
    /// with its border. It takes the place of [`background`](Self::background), which it
    /// overrides, and follows a look or display-setting change with no rebuild.
    pub fn material(mut self, role: MaterialRole) -> Self {
        self.material = Some(role);
        self
    }

    /// Corner radius in dp (use the `RADIUS` tokens).
    pub fn radius(mut self, dp: f32) -> Self {
        self.radius = dp;
        self
    }

    /// A drop shadow: the raised level's of the theme around the box
    /// ([`Levels::raised`](crate::Levels::raised)), so it follows the look and a
    /// [`theme_override`](crate::theme_override). Under the default look it is
    /// [`raised_shadow_style`]; a look whose raised level has no shadow draws none.
    pub fn shadow(mut self) -> Self {
        self.shadow = true;
        self
    }

    /// Pads the box by [`Env::safe_area`](framebind_core::Env::safe_area), the space the
    /// system bars and the keyboard cover on each side, on top of its own
    /// [`padding`](Self::padding). A change of the bars or the keyboard lays the box out again
    /// without a rebuild. Paints nothing of its own; a [`background`](Self::background) fills
    /// the padded part under the bars too. The area includes the keyboard, so no second inset
    /// is needed. Apply it once, at the app's root: each box that has it adds the whole area,
    /// so a nested one counts the bars twice.
    pub fn safe_area(mut self) -> Self {
        self.safe_area = true;
        self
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
            aspect_ratio: self.aspect_ratio,
            ..LayoutStyle::default()
        };
        // Read only when asked for, so a box without it never relays out for the bars.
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
                let theme = source.get();
                let explicit = Explicit {
                    background,
                    material,
                    radius,
                    shadow: raised_shadow(&theme, has_shadow),
                };
                card_visual(&theme, explicit)
            });
        } else if background.is_some() || material.is_some() || radius > 0.0 || has_shadow {
            cx.bind_visual(root, move || {
                let theme = source.get();
                let (fill, border) = surface_paint(&theme, background, material);
                Visual::default()
                    .background(fill)
                    .border(border)
                    .radii([radius; 4])
                    .shadow(raised_shadow(&theme, has_shadow))
            });
        }
        root
    }
}

/// What a caller set on a card with the [`Flex`] options, which win over the look's.
struct Explicit {
    background: Option<ColorRole>,
    material: Option<MaterialRole>,
    /// 0 when unset.
    radius: f32,
    shadow: Option<ShadowStyle>,
}

/// A card's look: the look's card material (unless the caller set a background or a material)
/// at its card level. An explicit radius replaces the level's, and an explicit shadow replaces
/// the level's, or stands where the level has none.
fn card_visual(theme: &Theme, explicit: Explicit) -> Visual {
    let level = theme.levels.card;
    let material = explicit
        .material
        .or(explicit.background.is_none().then_some(MaterialRole::Card));
    let (fill, border) = surface_paint(theme, explicit.background, material);
    let mut visual = level.visual(&theme.colors, fill, border);
    if explicit.radius > 0.0 {
        visual = visual.radii([explicit.radius; 4]);
    }
    match explicit.shadow {
        Some(shadow) => visual.shadow(shadow),
        None => visual,
    }
}

/// The shadow of a box that asked for one (`Flex::shadow`): the raised level's of `theme`.
fn raised_shadow(theme: &Theme, has_shadow: bool) -> Option<ShadowStyle> {
    if has_shadow {
        theme.levels.raised.shadow
    } else {
        None
    }
}

/// The fill and the border of a box: its material's when it has one, else its background role's.
fn surface_paint(
    theme: &Theme,
    background: Option<ColorRole>,
    material: Option<MaterialRole>,
) -> (Option<Rgba>, Option<(f32, Rgba)>) {
    match material {
        Some(role) => {
            let (fill, border) = theme.materials.get(role).paint(&theme.colors);
            (Some(fill), border)
        }
        None => (background.map(|role| theme.colors.get(role)), None),
    }
}

/// `a` and `b` added side by side.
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
pub fn column<C: Children + 'static>(c: C) -> Flex {
    Flex::new(Direction::Column, c)
}

/// A card: the look's card material and card level (in the default look `Surface`, a 16 dp
/// radius, a 1 dp `Separator` line and no shadow), padding `l`, and its children `SPACE.s` apart ([`Flex::gap`] changes it). A [`Flex::background`], [`Flex::material`],
/// [`Flex::radius`] or [`Flex::shadow`] set on it replaces the look's.
pub fn card<C: Children + 'static>(c: C) -> Flex {
    let mut card = column(c).padding(SPACE.l).gap(SPACE.s);
    card.card = true;
    card
}

/// Hidden from accessibility services: decoration says nothing, and what another node already
/// says is not read twice.
pub(crate) fn hidden() -> Semantics {
    Semantics {
        hidden: true,
        ..Semantics::default()
    }
}

/// Empty space that takes what the siblings leave. Accessibility services skip it.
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

/// A line in the `Separator` color, as wide as the look's `Controls::separator_width` (1 dp in
/// the default look). Accessibility services skip it.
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
