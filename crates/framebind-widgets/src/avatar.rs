//! The avatar: a circle with two initials or a picture, or a check while it is selected.
//! [`avatar`] builds it.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, Image, ImageFit, ImageState, Justify, LayoutStyle, Memo,
    Rgba, Role, Semantics, View, Visual,
};

use crate::containers::{fill_parent, hidden};
use crate::image::CIRCLE_RADIUS_DP;
use crate::look::{ThemeSource, theme_source};
use crate::theme::{Theme, TypeStyle};
use crate::{TextValue, icons};

/// The size of the initials in a circle of `SMALL_BELOW_DP` or more, and in a smaller one, in dp,
/// before the user's font scale.
const INITIALS_DP: f32 = 14.0;
const SMALL_INITIALS_DP: f32 = 11.0;
const SMALL_BELOW_DP: f32 = 32.0;

/// The weight of the initials.
const INITIALS_WEIGHT: u16 = 600;

/// The line height of the initials, as a multiple of their size.
const INITIALS_LINE_HEIGHT: f32 = 1.2;

/// The side of the check as a share of the circle's.
const CHECK_SHARE: f32 = 0.5;

/// The size the check's icon is made at; its layout gives it the size it is drawn at.
const CHECK_DP: f32 = 16.0;

type Reader<T> = Rc<dyn Fn() -> T>;

/// An avatar: see [`avatar`].
#[must_use]
pub struct Avatar {
    initials: Reader<String>,
    selected: Option<Reader<bool>>,
    label: Option<Reader<String>>,
    picture: Option<Image>,
}

/// A circle of the look's avatar size (`ListStyle::avatar_size`) with `initials` in it: two letters
/// in the muted text colour at weight 600, on a `Fill` disc with a `Separator` line. While
/// [`Avatar::selected`] reads true the disc is `PrimaryFill` and a check in `OnPrimary` takes the
/// initials' place. The circle keeps its size at a large font scale: the initials grow with it and
/// the circle's box cuts them; when they no longer fit its width the second letter wraps below the
/// first and is cut away, so no ellipsis shows. With [`Avatar::picture`] it shows a picture over
/// the disc once the picture is shown, and the initials until then.
///
/// It is not tappable and has no focus or hover state: its row is. To accessibility services it is
/// hidden, as the row that holds it says who it is; with [`Avatar::label`] it is an image named by
/// the label, and the initials, the picture and the check are not read.
pub fn avatar(initials: impl Into<TextValue>) -> Avatar {
    Avatar {
        initials: initials.into().into_reader(),
        selected: None,
        label: None,
        picture: None,
    }
}

impl Avatar {
    /// Shows the check in place of the initials while `f` reads true.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Rc::new(f));
        self
    }

    /// Makes the avatar an image named `label` for accessibility services, in place of being
    /// hidden ("Ana Brown").
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Shows `image` in the circle, cropped to fill it ([`ImageFit::Cover`]). The initials show
    /// while it loads and when it fails, and go once it is shown. While the avatar is
    /// [selected](Self::selected) the picture is hidden, and the check on its `PrimaryFill` disc
    /// takes its place.
    pub fn picture(mut self, image: Image) -> Self {
        self.picture = Some(image);
        self
    }
}

impl View for Avatar {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Avatar {
            initials,
            selected,
            label,
            picture,
        } = self;
        let source = theme_source(cx);
        let is_selected: Reader<bool> = selected.unwrap_or_else(|| Rc::new(|| false));
        let root = cx.element();
        let photo = picture.map(|image| build_picture(cx, image, &is_selected));
        let shown = photo.map(|(_, state)| state);
        let text = build_initials(cx, source, &initials, &is_selected, shown);
        let check = build_check(cx, source, &is_selected);
        match photo {
            Some((photo, _)) => cx.set_children(root, &[text, photo, check]),
            None => cx.set_children(root, &[text, check]),
        }
        cx.bind_layout(root, move || {
            let side = source.get().controls.list.avatar_size;
            LayoutStyle {
                width: Dimension::Dp(side),
                height: Dimension::Dp(side),
                shrink: 0.0,
                align_items: Align::Center,
                justify: Justify::Center,
                ..LayoutStyle::default()
            }
        });
        cx.bind_visual(root, move || disc(&source.get(), is_selected()));
        match label {
            Some(label) => cx.bind_semantics(root, move || Semantics {
                role: Role::Image,
                label: Some(label()),
                ..Semantics::default()
            }),
            None => cx.bind_semantics(root, hidden),
        }
        root
    }
}

/// The disc: `Fill` with a `Separator` line, or `PrimaryFill` with a line of its own colour, as
/// round as its box and clipped to it.
fn disc(theme: &Theme, selected: bool) -> Visual {
    let (c, controls) = (theme.colors, theme.controls);
    let (fill, line) = if selected {
        (c.primary_fill, c.primary_fill)
    } else {
        (c.fill, c.separator)
    };
    Visual::default()
        .background(fill)
        .border((controls.separator_width, line))
        .radii([controls.list.avatar_size / 2.0; 4])
        .clip(true)
}

/// The picture over the disc, round by the image widget's rule, and its state; hidden while the
/// avatar is selected.
fn build_picture(
    cx: &mut BuildCx,
    image: Image,
    selected: &Reader<bool>,
) -> (ElementId, Memo<ImageState>) {
    let photo = cx.image(image, ImageFit::Cover);
    let selected = Rc::clone(selected);
    cx.bind_layout(photo, fill_parent);
    cx.bind_visual(photo, move || {
        let opacity = if selected() { 0.0 } else { 1.0 };
        Visual::default()
            .radii([CIRCLE_RADIUS_DP; 4])
            .opacity(opacity)
    });
    cx.bind_semantics(photo, hidden);
    (photo, cx.image_state(photo))
}

/// The initials, clear while the avatar is selected or its picture is shown.
fn build_initials(
    cx: &mut BuildCx,
    source: ThemeSource,
    initials: &Reader<String>,
    selected: &Reader<bool>,
    picture: Option<Memo<ImageState>>,
) -> ElementId {
    let (read, selected) = (Rc::clone(initials), Rc::clone(selected));
    let text = cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let size = if theme.controls.list.avatar_size < SMALL_BELOW_DP {
                SMALL_INITIALS_DP
            } else {
                INITIALS_DP
            };
            let style = TypeStyle::new(size, INITIALS_LINE_HEIGHT)
                .with_weight(INITIALS_WEIGHT)
                .text_style();
            let covered = picture.is_some_and(|state| state.get() == ImageState::Shown);
            let color = if selected() || covered {
                Rgba(0, 0, 0, 0)
            } else {
                theme.colors.on_surface_muted
            };
            (style, color)
        },
    );
    cx.bind_semantics(text, hidden);
    text
}

/// The check, centred over the disc in a box of its own, clear while the avatar is not selected.
fn build_check(cx: &mut BuildCx, source: ThemeSource, selected: &Reader<bool>) -> ElementId {
    let overlay = cx.element();
    let selected = Rc::clone(selected);
    let glyph = cx.icon(icons::CHECK, CHECK_DP, move || {
        if selected() {
            source.get().colors.on_primary
        } else {
            Rgba(0, 0, 0, 0)
        }
    });
    cx.set_children(overlay, &[glyph]);
    cx.bind_layout(glyph, move || {
        let side = source.get().controls.list.avatar_size * CHECK_SHARE;
        LayoutStyle {
            width: Dimension::Dp(side),
            height: Dimension::Dp(side),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    cx.bind_layout(overlay, || LayoutStyle {
        align_items: Align::Center,
        justify: Justify::Center,
        ..fill_parent()
    });
    cx.bind_semantics(overlay, hidden);
    overlay
}
