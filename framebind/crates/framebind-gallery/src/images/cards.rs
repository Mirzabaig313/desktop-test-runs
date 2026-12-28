//! The Images page's cards for bundled pictures, transparent edges, avatars and illustrations.

use framebind_core::{Image, ImageFit, View};
use framebind_widgets::{
    ColorRole, RADIUS, SPACE, avatar, card, column, icons, illustration, image, row,
};

use super::photos::{self, PUPPY_LABEL};
use crate::card_header;

/// Pictures compiled into the library, a JPEG and a PNG with transparency.
const BUNDLED: [(&[u8], &str); 2] = [
    (
        include_bytes!("../../../../android/gallery/src/main/assets/images/majorca-sunset.jpg"),
        "Majorca at sunset, from above",
    ),
    // Shared with the hostile card, so the file is in the library once.
    (super::hostile::FIXTURE, "Carnival mask"),
];

const AVATARS: [(&str, &str); 3] = [
    ("MP", "Macaw parrot"),
    ("HS", "Head of a stallion"),
    ("MD", "Mallard duck"),
];

const ILLUSTRATION_DP: f32 = 64.0;

/// A square picture, or an empty square when there is none.
fn square(source: Option<Image>, label: &'static str) -> Box<dyn View> {
    match source {
        Some(picture) => Box::new(image(picture).radius(RADIUS.m).label(label)),
        None => super::empty_box(1.0),
    }
}

pub(super) fn bundled() -> impl View {
    let pictures: Vec<Box<dyn View>> = BUNDLED
        .iter()
        .map(|&(bytes, label)| super::square_cell(square(Image::from_static(bytes).ok(), label)))
        .collect();
    card((
        card_header("In the library", "2 pictures"),
        row(pictures).gap(SPACE.s),
    ))
}

/// A photo whose edges fade to transparent, over a strong colour and over a quiet one.
pub(super) fn transparent_edges(photos: &[Option<Image>]) -> impl View + use<> {
    let puppy = photos::index_of(PUPPY_LABEL).and_then(|i| photos[i].clone());
    let over = |fill: ColorRole| -> Box<dyn View> {
        let inside: Box<dyn View> = match puppy.clone() {
            Some(picture) => Box::new(
                image(picture)
                    .content_fit(ImageFit::Contain)
                    .label(PUPPY_LABEL),
            ),
            None => super::empty_box(1.0),
        };
        Box::new(
            column((inside,))
                .background(fill)
                .radius(RADIUS.m)
                .padding(SPACE.s)
                .grow(1.0)
                .aspect_ratio(1.0),
        )
    };
    card((
        card_header("Transparent edges", "over colour"),
        row((over(ColorRole::PrimaryFill), over(ColorRole::Fill))).gap(SPACE.s),
    ))
}

/// Each avatar shows its initials until its photo is there.
pub(super) fn avatars(photos: &[Option<Image>]) -> impl View + use<> {
    let avatars: Vec<Box<dyn View>> = AVATARS
        .iter()
        .map(|&(initials, label)| {
            let mut a = avatar(initials).label(label);
            if let Some(picture) = photos::index_of(label).and_then(|i| photos[i].clone()) {
                a = a.picture(picture);
            }
            Box::new(a) as Box<dyn View>
        })
        .collect();
    card((
        card_header("Avatars", "photos in circles"),
        row(avatars).gap(SPACE.m),
    ))
}

/// Icon outlines in layers. The colours are roles for icons and text, which stay readable on a card
/// in light and dark.
pub(crate) fn illustrations() -> impl View {
    card((
        card_header("Illustrations", "icons in layers"),
        row((
            illustration()
                .layer(icons::FOLDER, ColorRole::Icon)
                .layer(icons::STAR, ColorRole::Primary)
                .size(ILLUSTRATION_DP)
                .label("A folder with a star"),
            illustration()
                .layer(icons::LOCK, ColorRole::OnSurfaceMuted)
                .layer(icons::KEY_ROUND, ColorRole::Primary)
                .size(ILLUSTRATION_DP)
                .label("A lock and its key"),
            illustration()
                .layer(icons::SUN, ColorRole::OnSurfaceMuted)
                .layer(icons::MOON, ColorRole::Primary)
                .size(ILLUSTRATION_DP)
                .label("Sun and moon"),
        ))
        .gap(SPACE.l),
    ))
}
