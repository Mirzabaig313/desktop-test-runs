//! The Images page's 36 photos: CC0 files from Wikimedia Commons in
//! `android/gallery/src/main/assets/images/`, with their sources and licences in `SOURCES.txt`
//! beside them. They cover JPEG, PNG, HEIF and WebP.
//!
//! The desktop decoder does not read HEIF, so Linux and Windows ask for JPEG copies ([`file_on`]).
//! Those are in `crates/framebind-gallery-desktop/assets/images/`.

use std::borrow::Cow;

use framebind_core::Image;

/// False on Linux and Windows.
pub(crate) const READS_HEIF: bool = !cfg!(any(target_os = "linux", target_os = "windows"));

pub(crate) const FOLDER: &str = "images";

pub(crate) const PER_ROW: usize = 3;

/// A file in [`FOLDER`], and the label a screen reader reads for it.
pub(crate) struct Photo {
    pub(crate) file: &'static str,
    pub(crate) label: &'static str,
}

/// In the order the page shows them.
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

/// The page's first picture. `scripts/compare.sh` looks for this label.
pub(crate) const HERO_LABEL: &str = "Mountain by a lake";

/// The photo with soft transparent edges.
pub(crate) const PUPPY_LABEL: &str = "Jack Russell puppy";

const fn photo(file: &'static str, label: &'static str) -> Photo {
    Photo { file, label }
}

/// The file to show for the photo `file`: a JPEG in place of a HEIF where that cannot be read.
pub(crate) fn file_on(file: &'static str, reads_heif: bool) -> Cow<'static, str> {
    match file.strip_suffix(".heic") {
        Some(name) if !reads_heif => Cow::Owned(format!("{name}.jpg")),
        _ => Cow::Borrowed(file),
    }
}

pub(crate) fn path(file: &str) -> String {
    format!("{FOLDER}/{file}")
}

/// One image for each of [`PHOTOS`]. A path that the asset rules refuse is `None`.
pub(crate) fn images() -> Vec<Option<Image>> {
    PHOTOS
        .iter()
        .map(|p| Image::from_asset(&path(&file_on(p.file, READS_HEIF))).ok())
        .collect()
}

pub(crate) fn index_of(label: &str) -> Option<usize> {
    PHOTOS.iter().position(|p| p.label == label)
}
