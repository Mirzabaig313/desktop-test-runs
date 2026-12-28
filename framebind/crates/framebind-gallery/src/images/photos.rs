//! The Images page's 36 photos: CC0 files from Wikimedia Commons in the gallery app's assets
//! (`android/gallery/src/main/assets/images/`), with the source page, licence and encoding of
//! each in `SOURCES.txt` beside them. JPEG, PNG (four with transparency), HEIF and WebP, so the
//! page shows every format the platform decoders read. Each photo has the label a screen reader
//! reads for it.
//!
//! The desktop hosts' decoder does not read HEIF, so on Linux and Windows the four HEIF photos are
//! asked for as JPEG ([`file_on`]). Those copies are in `crates/framebind-gallery-desktop/assets/images/`,
//! which no phone and no Apple app carries.

use std::borrow::Cow;

use framebind_core::Image;

/// Whether this system's pictures can be HEIF: on every one but Linux and Windows.
pub(crate) const READS_HEIF: bool = !cfg!(any(target_os = "linux", target_os = "windows"));

/// The photos' folder in the app's assets.
pub(crate) const FOLDER: &str = "images";

/// How many thumbnails a row holds.
pub(crate) const PER_ROW: usize = 3;

/// One photo: its file in [`FOLDER`] and what it shows.
pub(crate) struct Photo {
    pub(crate) file: &'static str,
    pub(crate) label: &'static str,
}

/// The photos in the order the thumbnails show them, rows of [`PER_ROW`]. The formats are mixed
/// along the rows, so a fling meets each of them.
pub(crate) const PHOTOS: [Photo; 36] = [
    photo("antique-clock.webp", "Antique clock"),
    photo(
        "moselle-bridge.webp",
        "Bridge over the Moselle at Güls, about 1879",
    ),
    photo("carnival-mask.png", "Carnival mask"),
    photo("university-at-dusk.webp", "University campus at dusk"),
    photo("macarons.jpg", "Macarons in a box"),
    photo("macaw.jpg", "Macaw parrot"),
    photo("espresso.jpg", "Espresso pouring from a machine"),
    photo("machu-picchu.heic", "Machu Picchu in mist"),
    photo("blossom-twig.jpg", "Blossom on a twig"),
    photo("mailbox.png", "Mailbox"),
    photo("car-headlight.jpg", "Headlight of a vintage car"),
    photo("rotary-phone.png", "Rotary phone"),
    photo("leaf.jpg", "Leaf, close up"),
    photo("jellyfish.jpg", "Jellyfish"),
    photo("dragonfly.jpg", "Yellow dragonfly"),
    photo("sanctuary-flowers.jpg", "Flowers in a sanctuary garden"),
    photo("madeira-rooftop.jpg", "Rooftop on Madeira at sunset"),
    photo("madrid-facade.jpg", "Building facade in Madrid"),
    photo("forest.jpg", "Forest"),
    photo("bouquet.jpg", "Bouquet from above"),
    photo("canyon.heic", "Canyon"),
    photo("magnolia.jpg", "Magnolia blossom"),
    photo("ocean-waves.jpg", "Ocean waves"),
    photo("mailboxes.jpg", "Row of numbered mailboxes"),
    photo("mountain-lake.heic", HERO_LABEL),
    photo("stallion.jpg", "Head of a stallion"),
    photo("tree-bark.jpg", "Tree bark"),
    photo("majorca-sunset.jpg", "Majorca at sunset, from above"),
    photo("waffles.jpg", "Waffles"),
    photo("pasta.jpg", "Making pasta"),
    photo("maldives.heic", "Tropical island in the Maldives"),
    photo("mallard.jpg", "Mallard duck"),
    photo("pizza.png", "Pizza quattro stagioni"),
    photo("blue-flowers.png", "Blue flowers"),
    photo("puerto-madero.webp", "Puerto Madero, Buenos Aires"),
    photo("puppy.png", PUPPY_LABEL),
];

/// The hero's photo, the page's first picture: its label is what `compare.sh` looks for to know
/// the page is on screen.
pub(crate) const HERO_LABEL: &str = "Mountain by a lake";

/// The photo with soft transparent edges, which the transparent-edges card shows over colour.
pub(crate) const PUPPY_LABEL: &str = "Jack Russell puppy";

const fn photo(file: &'static str, label: &'static str) -> Photo {
    Photo { file, label }
}

/// The file that a system which reads HEIF or not (`reads_heif`) shows for the photo `file`.
pub(crate) fn file_on(file: &'static str, reads_heif: bool) -> Cow<'static, str> {
    match file.strip_suffix(".heic") {
        Some(name) if !reads_heif => Cow::Owned(format!("{name}.jpg")),
        _ => Cow::Borrowed(file),
    }
}

/// The asset path of `file`.
pub(crate) fn path(file: &str) -> String {
    format!("{FOLDER}/{file}")
}

/// One image for each photo, in [`PHOTOS`]' order, made once for the page so a row built again
/// after a fling shares the pictures already decoded. A path the asset rules refuse is `None`
/// (none is; the tests check each).
pub(crate) fn images() -> Vec<Option<Image>> {
    PHOTOS
        .iter()
        .map(|p| Image::from_asset(&path(&file_on(p.file, READS_HEIF))).ok())
        .collect()
}

/// The place in [`PHOTOS`] of the photo labelled `label`.
pub(crate) fn index_of(label: &str) -> Option<usize> {
    PHOTOS.iter().position(|p| p.label == label)
}
