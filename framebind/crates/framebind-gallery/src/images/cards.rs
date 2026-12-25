//! The Images page's cards below the thumbnails: two pictures bundled in the library, a picture
//! with soft transparent edges over colour, avatars with photos, and illustrations.

use framebind_core::{Image, ImageFit, View};
use framebind_widgets::{
    ColorRole, RADIUS, SPACE, avatar, card, column, icons, illustration, image, row,
};

use super::photos::{self, PUPPY_LABEL};
use crate::card_header;

/// The two pictures in the library: a JPEG and a PNG with transparency, read with no asset
/// reader.
const BUNDLED: [(&[u8], &str); 2] = [
    (
        include_bytes!("../../../../android/gallery/src/main/assets/images/majorca-sunset.jpg"),
        "Majorca at sunset, from above",
    ),
    // The hostile card's fixture, so the library holds the file once.
    (super::hostile::FIXTURE, "Carnival mask"),
];

/// The avatars: initials and the photo each shows.
const AVATARS: [(&str, &str); 3] = [
    ("MP", "Macaw parrot"),
    ("HS", "Head of a stallion"),
    ("MD", "Mallard duck"),
];

/// The illustrations' side, in dp.
const ILLUSTRATION_DP: f32 = 64.0;

/// A square picture from `image`, or an empty square when there is none.
fn square(source: Option<Image>, label: &'static str) -> Box<dyn View> {
    match source {
        Some(picture) => Box::new(image(picture).radius(RADIUS.m).label(label)),
        None => super::empty_box(1.0),
    }
}

/// The two pictures bundled in the library (`Image::from_static`).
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

/// The puppy's photo, whose edges fade to transparent, over a strong colour and over the
/// surface: where the colour form of the picture shows at partial alpha.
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

/// Avatars with photos; each shows its initials until its photo is shown.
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

/// Illustrations of several colours, each made of icon outlines. Each layer takes a role meant
/// for icons and text on a surface, which reads on the card in both modes; the tile roles are
/// fills, which a look may draw as the card's quiet fill.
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
