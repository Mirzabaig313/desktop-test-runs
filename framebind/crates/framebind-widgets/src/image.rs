//! The image widget. Its background is the placeholder colour, which goes once the picture is
//! drawn.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, ElementId, Image, ImageFit, ImageState, LayoutStyle, MAX_DP, Memo, View,
    Visual, effect, untrack,
};

use crate::TextValue;
use crate::containers::name_image;
use crate::look::{ThemeSource, theme_source};
use crate::theme::ColorRole;

type Reader<T> = Rc<dyn Fn() -> T>;

/// A radius that makes a box of any size round, as renderers limit it to half the shorter side.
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

/// A picture, decoded off the UI thread at about the size it is drawn and cropped to fill its box.
/// A placeholder colour shows while it loads and when it fails.
///
/// A picture has no size of its own. With an [`aspect_ratio`](ImageView::aspect_ratio) the box
/// takes one side from its parent and the other from the ratio. Without one it fills its parent,
/// which then needs a size.
///
/// Screen readers skip it unless it has a [`label`](ImageView::label), which makes it an image with
/// that name.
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
    /// How the picture fills the box: [`ImageFit::Cover`] crops it and is the default,
    /// [`ImageFit::Contain`] shows all of it, and [`ImageFit::Fill`] stretches it.
    pub fn content_fit(mut self, fit: ImageFit) -> Self {
        self.content_fit = fit;
        self
    }

    /// Corner radius in dp. Use the [`RADIUS`](crate::RADIUS) tokens.
    pub fn radius(mut self, dp: f32) -> Self {
        self.radius = dp;
        self
    }

    /// Makes the box as round as its shorter side allows: a square becomes a circle. It overrides
    /// [`radius`](Self::radius).
    pub fn circle(mut self) -> Self {
        self.circle = true;
        self
    }

    /// Sizes the box by `ratio`, its width over its height (`16.0 / 9.0`), as
    /// [`Flex::aspect_ratio`](crate::Flex::aspect_ratio) does. A ratio that is not finite or not
    /// above 0 is ignored.
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = Some(ratio);
        self
    }

    /// The name for screen readers, which skip the picture otherwise. Leave it out when a text
    /// beside it says the same.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// The colour that fills the box while the picture loads and when it fails. [`ColorRole::Fill`]
    /// by default.
    pub fn placeholder_color(mut self, role: ColorRole) -> Self {
        self.placeholder_color = role;
        self
    }

    /// Runs `f` with each new state of the picture, but not for the first [`ImageState::Loading`].
    /// The state goes back to `Loading` when the picture is decoded again after its texture was
    /// lost. Signals that `f` reads do not run it again.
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
        name_image(cx, e, label);
        if let Some(f) = on_state {
            report_states(state, f);
        }
        e
    }
}

fn layout(aspect_ratio: Option<f32>) -> LayoutStyle {
    let ratio = aspect_ratio.filter(|r| r.is_finite() && *r > 0.0);
    LayoutStyle {
        aspect_ratio: ratio,
        grow: if ratio.is_some() { 0.0 } else { 1.0 },
        // Without this the box would be 0 wide in a parent that centres its children.
        align_self: Some(Align::Stretch),
        ..LayoutStyle::default()
    }
}

fn look(
    source: ThemeSource,
    state: Memo<ImageState>,
    placeholder: ColorRole,
    radius: f32,
) -> Visual {
    let fill = (state.get() != ImageState::Shown).then(|| source.get().colors.get(placeholder));
    Visual::default().background(fill).radii([radius; 4])
}

/// Calls `f` with each state after the first.
fn report_states(state: Memo<ImageState>, f: Rc<dyn Fn(ImageState)>) {
    let last = Cell::new(ImageState::Loading);
    effect(move || {
        let now = state.get();
        if now != last.replace(now) {
            untrack(|| f(now));
        }
    });
}
