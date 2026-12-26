//! The image widget: a picture from the app's image cache on a placeholder colour that shows
//! while the picture loads or fails. [`image`] builds it.
//!
//! The widget is one [`BuildCx::image`] element: its background is the placeholder, bound to
//! the element's [`BuildCx::image_state`], so it is painted while the picture is not shown and is
//! gone in the frame after the picture first draws.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, ElementId, Image, ImageFit, ImageState, LayoutStyle, MAX_DP, Memo, Role,
    Semantics, View, Visual, effect, untrack,
};

use crate::TextValue;
use crate::containers::hidden;
use crate::look::{ThemeSource, theme_source};
use crate::theme::ColorRole;

type Reader<T> = Rc<dyn Fn() -> T>;

/// The radius that makes a picture round, in dp: the largest length. Every renderer limits a
/// radius to half the shorter side, so a box of any size is as round as it can be. The avatar's
/// picture uses it too.
pub(crate) const CIRCLE_RADIUS_DP: f32 = MAX_DP;

/// An image: see [`image`].
#[must_use]
pub struct ImageView {
    image: Image,
    content_fit: ImageFit,
    radius: f32,
    circle: bool,
    aspect_ratio: Option<f32>,
    label: Option<Reader<String>>,
    placeholder_color: ColorRole,
    on_state: Option<Rc<dyn Fn(ImageState)>>,
}

/// A picture from `image`, decoded off the UI thread at about the size it is drawn, fitted by
/// [`ImageFit::Cover`] (it fills the box, centred, and what passes the box is cropped), with
/// square corners.
///
/// Until the picture is shown, and when it fails, the box is filled with the placeholder colour,
/// [`ColorRole::Fill`] unless [`placeholder_color`](ImageView::placeholder_color) says otherwise; a theme
/// switch repaints it without a rebuild.
///
/// A picture has no size of its own. With [`aspect_ratio`](ImageView::aspect_ratio) the box
/// takes the width its parent gives it (the width of a column, or a row's height times the
/// ratio) and the other side from the ratio. Without it the box fills its parent: it grows on
/// the parent's main axis and stretches across it, so give the parent a size. Both hold in a
/// parent that centres its children too: the box stretches across it whatever the parent's
/// alignment.
///
/// Without a [`label`](ImageView::label) it is decoration, hidden from accessibility services;
/// with one it is one image named by the label.
///
/// ```
/// use framebind_core::{Image, View};
/// use framebind_widgets::{column, image, text};
///
/// /// A picture from the app's assets, or a line of text when its path is not one.
/// fn app() -> impl View {
///     let cover = Image::from_asset("covers/spring.webp");
///     column(match cover {
///         Ok(cover) => vec![Box::new(image(cover).label("Spring").radius(12.0)) as Box<dyn View>],
///         Err(error) => vec![Box::new(text(error.to_string())) as Box<dyn View>],
///     })
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn image(image: Image) -> ImageView {
    ImageView {
        image,
        content_fit: ImageFit::Cover,
        radius: 0.0,
        circle: false,
        aspect_ratio: None,
        label: None,
        placeholder_color: ColorRole::Fill,
        on_state: None,
    }
}

impl ImageView {
    /// How the picture fills the box: [`ImageFit::Cover`] by default, [`ImageFit::Contain`] to
    /// show it whole inside the box (the placeholder is gone beside it once it is shown),
    /// [`ImageFit::Fill`] to stretch it.
    pub fn content_fit(mut self, fit: ImageFit) -> Self {
        self.content_fit = fit;
        self
    }

    /// Corner radius in dp (use the `RADIUS` tokens), for the picture and the placeholder.
    pub fn radius(mut self, dp: f32) -> Self {
        self.radius = dp;
        self
    }

    /// Makes the box round: every corner as round as the shorter side allows, so a square box
    /// is a circle. It takes the place of [`radius`](Self::radius).
    pub fn circle(mut self) -> Self {
        self.circle = true;
        self
    }

    /// Sizes the box by `ratio`, its width over its height (`16.0 / 9.0` for a 16:9 box), as
    /// [`Flex::aspect_ratio`](crate::Flex::aspect_ratio) does: the side the layout gives sets
    /// the other. A ratio that is not finite or not above 0 is ignored, and the box then fills
    /// its parent as without one.
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = Some(ratio);
        self
    }

    /// Says what the picture shows: a text or a signal, read again when it changes.
    /// Accessibility services read it as one image with this name. Leave it off when a text
    /// beside it says the same.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// The colour that fills the box while the picture loads and when it fails;
    /// [`ColorRole::Fill`] by default.
    pub fn placeholder_color(mut self, role: ColorRole) -> Self {
        self.placeholder_color = role;
        self
    }

    /// Runs `f` with each new state of the picture: [`ImageState::Shown`] once it is drawn,
    /// [`ImageState::Failed`] when it cannot be, and [`ImageState::Loading`] when it is decoded
    /// again after its texture was lost. It is not called for the first `Loading`. A state
    /// changes after the paint that finds it, and `f` runs before that frame ends; a signal `f`
    /// reads does not make it run again.
    pub fn on_state(mut self, f: impl Fn(ImageState) + 'static) -> Self {
        self.on_state = Some(Rc::new(f));
        self
    }
}

impl View for ImageView {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let ImageView {
            image,
            content_fit,
            radius,
            circle,
            aspect_ratio,
            label,
            placeholder_color,
            on_state,
        } = self;
        let source = theme_source(cx);
        let e = cx.image(image, content_fit);
        let state = cx.image_state(e);
        cx.bind_layout(e, move || layout(aspect_ratio));
        let radius = if circle { CIRCLE_RADIUS_DP } else { radius };
        cx.bind_visual(e, move || look(source, state, placeholder_color, radius));
        match label {
            Some(label) => cx.bind_semantics(e, move || Semantics {
                role: Role::Image,
                label: Some(label()),
                ..Semantics::default()
            }),
            None => cx.bind_semantics(e, hidden),
        }
        if let Some(f) = on_state {
            report_states(state, f);
        }
        e
    }
}

/// The box: from the ratio when there is one, else filling the parent.
fn layout(aspect_ratio: Option<f32>) -> LayoutStyle {
    let ratio = aspect_ratio.filter(|r| r.is_finite() && *r > 0.0);
    LayoutStyle {
        aspect_ratio: ratio,
        grow: if ratio.is_some() { 0.0 } else { 1.0 },
        // Across a parent that centres its children, a box with no size of its own would be 0.
        align_self: Some(Align::Stretch),
        ..LayoutStyle::default()
    }
}

/// The corners, and the placeholder while the picture is not shown.
fn look(
    source: ThemeSource,
    state: Memo<ImageState>,
    placeholder: ColorRole,
    radius: f32,
) -> Visual {
    let fill = (state.get() != ImageState::Shown).then(|| source.get().colors.get(placeholder));
    Visual::default().background(fill).radii([radius; 4])
}

/// Calls `f` with each state after the first, untracked.
fn report_states(state: Memo<ImageState>, f: Rc<dyn Fn(ImageState)>) {
    let last = Cell::new(ImageState::Loading);
    effect(move || {
        let now = state.get();
        if now != last.replace(now) {
            untrack(|| f(now));
        }
    });
}
