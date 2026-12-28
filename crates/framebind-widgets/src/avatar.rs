//! The avatar: a circle with initials, a picture or a check.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, Image, ImageFit, ImageState, Justify, LayoutStyle, Memo,
    Rgba, View, Visual,
};

use crate::containers::{fill_parent, hidden, name_image};
use crate::icon::square;
use crate::image::CIRCLE_RADIUS_DP;
use crate::look::{ThemeSource, theme_source};
use crate::theme::{Theme, TypeStyle};
use crate::{TextValue, icons};

/// Text sizes in dp, before the user's font scale. Circles below `SMALL_BELOW_DP` use the small
/// one.
const INITIALS_DP: f32 = 14.0;
const SMALL_INITIALS_DP: f32 = 11.0;
const SMALL_BELOW_DP: f32 = 32.0;

const INITIALS_WEIGHT: u16 = 600;

/// A multiple of the text size.
const INITIALS_LINE_HEIGHT: f32 = 1.2;

/// The side of the check as a share of the circle's.
const CHECK_SHARE: f32 = 0.5;

/// The size the icon is made at. Its layout sets the drawn size.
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

/// A circle with two initials, for a person or an account. The look sets its size
/// (`ListStyle::avatar_size`).
///
/// It shows a check while [`Avatar::selected`] reads true, and a picture once [`Avatar::picture`]
/// has loaded one. The circle does not grow with the user's font scale: initials that no longer fit
/// are cut off.
///
/// An avatar takes no taps, as the row that holds it does. Screen readers skip it unless it has an
/// [`Avatar::label`], which makes it an image with that name.
pub fn avatar(initials: impl Into<TextValue>) -> Avatar {
    Avatar {
        initials: initials.into().into_reader(),
        selected: None,
        label: None,
        picture: None,
    }
}

impl Avatar {
    /// Shows a check on the accent colour in place of the initials while `f` reads true.
    pub fn selected(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Rc::new(f));
        self
    }

    /// Names the avatar for screen readers, which skip it otherwise.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Shows `image` in the circle, cropped to fill it. The initials show while it loads and when
    /// it fails. The check covers it while the avatar is [selected](Self::selected).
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
        name_image(cx, root, label);
        root
    }
}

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

/// The picture over the disc, hidden while the avatar is selected.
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

/// The initials, transparent while the check or the picture is shown.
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

/// The check, transparent while the avatar is not selected.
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
        square(source.get().controls.list.avatar_size * CHECK_SHARE)
    });
    cx.bind_layout(overlay, || LayoutStyle {
        align_items: Align::Center,
        justify: Justify::Center,
        ..fill_parent()
    });
    cx.bind_semantics(overlay, hidden);
    overlay
}
