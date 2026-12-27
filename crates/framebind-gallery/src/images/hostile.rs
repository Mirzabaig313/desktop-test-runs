//! The hostile card: files the platform decoder must refuse, each made in code from one fixture
//! (no hostile file is stored), and asset paths the image source must refuse. The fixture itself
//! is the card's first row, so the card shows the decoder reading the good file beside the
//! refusals. On Linux and Windows a whole HEIF photo is one more row: the desktop hosts' decoder does
//! not read that format. Each row is a picture box of one size and one line, `<name>: <state>`.

use std::rc::Rc;

use framebind_core::image::{ImageError, MAX_ASSET_PATH_BYTES};
use framebind_core::{
    Align, BuildCx, Dimension, ElementId, Image, ImageState, LayoutStyle, Signal, View, signal,
};
use framebind_widgets::{ColorRole, RADIUS, SPACE, card, column, image, row, text};

use super::photos;
use crate::card_header;

/// The card's fixture: a PNG with transparency from the page's photos, in the library.
pub(crate) const FIXTURE: &[u8] =
    include_bytes!("../../../../android/gallery/src/main/assets/images/carnival-mask.png");

/// The row of a format that the desktop hosts' decoder does not read, and the photo it holds.
#[cfg(any(target_os = "linux", target_os = "windows"))]
const HEIF: Option<(&str, &[u8])> = Some((
    "HEIF",
    include_bytes!("../../../../android/gallery/src/main/assets/images/mountain-lake.heic"),
));
/// The phones and the Mac read HEIF.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
const HEIF: Option<(&str, &[u8])> = None;

/// Where a PNG keeps its width and height: after the 8-byte signature, the chunk's length and
/// type (`IHDR`), 4 bytes each.
pub(crate) const PNG_SIDES_AT: usize = 16;

/// The side of each row's picture box, in dp: one size for every row, so the lines start at one
/// x whatever their length or their picture's state. It is this gallery card's thumbnail size in
/// both densities, a fixed size of the card's design, not a token of the look.
const THUMBNAIL_DP: f32 = 48.0;

/// The name of the fixture's own row.
pub(crate) const FIXTURE_NAME: &str = "The file itself";

/// The names of the refused asset paths' rows, in order.
pub(crate) const PATH_NAMES: [&str; 3] = ["Path that climbs", "Absolute path", "Path too long"];

/// A hostile file: its row's name and its bytes.
pub(crate) struct HostileFile {
    pub(crate) name: &'static str,
    pub(crate) bytes: Vec<u8>,
}

/// The hostile files made from `fixture`, whose width and height are the 8 bytes at `sides_at`:
/// an empty file, its first half, its first 4 bytes inverted (no format's signature), its sides
/// set to 0, and its sides set to over 2 billion pixels each.
pub(crate) fn derived(fixture: &[u8], sides_at: usize) -> Vec<HostileFile> {
    let with_sides = |value: u8| {
        let mut bytes = fixture.to_vec();
        if let Some(sides) = bytes.get_mut(sides_at..sides_at + 8) {
            sides.fill(value);
        }
        bytes
    };
    let mut not_picture = fixture.to_vec();
    for byte in not_picture.iter_mut().take(4) {
        *byte = !*byte;
    }
    vec![
        hostile("Empty file", Vec::new()),
        hostile("Cut in half", fixture[..fixture.len() / 2].to_vec()),
        hostile("Not a picture", not_picture),
        hostile("Zero sides", with_sides(0)),
        hostile("Huge sides", with_sides(0x7f)),
    ]
}

fn hostile(name: &'static str, bytes: Vec<u8>) -> HostileFile {
    HostileFile { name, bytes }
}

/// The refused asset paths, in [`PATH_NAMES`]' order: one that climbs out of the folder, one
/// from the root, and one of exactly one byte past [`MAX_ASSET_PATH_BYTES`].
pub(crate) fn refused_paths() -> [String; 3] {
    let file = photos::path("puppy.png");
    let folder = format!("{}/", photos::FOLDER);
    let long = format!(
        "{folder}{}",
        "a".repeat(MAX_ASSET_PATH_BYTES + 1 - folder.len())
    );
    [format!("../{file}"), format!("/{file}"), long]
}

/// One row of the card: its name, its picture's source (an error when the source itself was
/// refused) and the word its line shows.
#[derive(Clone)]
pub(crate) struct HostileRow {
    name: &'static str,
    source: Result<Image, ImageError>,
    state: Signal<String>,
}

/// The card's rows on `fixture` (the page gives [`FIXTURE`] and [`PNG_SIDES_AT`]): the fixture's
/// own, one for each file [`derived`] from it, the HEIF row on a desktop, and one for each refused
/// path. Made once for the
/// page, in its scope (each row holds a signal), so a rebuild of the card's list row reads the
/// same pictures and starts no decode again.
pub(crate) fn rows(fixture: &'static [u8], sides_at: usize) -> Vec<HostileRow> {
    let mut sources = vec![(FIXTURE_NAME, Image::from_static(fixture))];
    for file in derived(fixture, sides_at) {
        sources.push((file.name, Image::from_bytes(file.bytes)));
    }
    sources.extend(HEIF.map(|(name, bytes)| (name, Image::from_static(bytes))));
    for (name, path) in PATH_NAMES.into_iter().zip(refused_paths()) {
        sources.push((name, Image::from_asset(&path)));
    }
    sources
        .into_iter()
        .map(|(name, source)| {
            let first = match &source {
                Ok(_) => "loading".to_owned(),
                Err(error) => refused(*error),
            };
            HostileRow {
                name,
                source,
                state: signal(first),
            }
        })
        .collect()
}

/// The card: a header and one line for each of `rows`.
pub(crate) fn files_card(rows: &[HostileRow]) -> impl View + use<> {
    let mut lines: Vec<Box<dyn View>> = vec![Box::new(card_header("Hostile files", "refused"))];
    lines.extend(
        rows.iter()
            .map(|r| Box::new(picture_row(r.clone())) as Box<dyn View>),
    );
    card(lines)
}

/// One row: the picture in a box of [`THUMBNAIL_DP`], or the placeholder in that box when the
/// source itself was refused, and the line that names the row and its state, centred on it.
fn picture_row(row_of: HostileRow) -> impl View {
    let HostileRow {
        name,
        source,
        state,
    } = row_of;
    let picture: Box<dyn View> = match source {
        Ok(img) => Box::new(
            image(img)
                .radius(RADIUS.s)
                .on_state(move |s| state.set(state_word(s))),
        ),
        // The image widget's own placeholder colour, so a refused source looks as a refused
        // decode does.
        Err(_) => Box::new(
            column(Vec::<Box<dyn View>>::new())
                .background(ColorRole::Fill)
                .radius(RADIUS.s)
                .grow(1.0),
        ),
    };
    let line = Rc::new(move || format!("{name}: {}", state.get()));
    row((
        thumbnail(picture),
        column((text(move || line()),)).grow(1.0),
    ))
    .align(Align::Center)
    .gap(SPACE.m)
}

/// A box [`THUMBNAIL_DP`] square that never shrinks, filled by `picture`.
fn thumbnail(picture: Box<dyn View>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            width: Dimension::Dp(THUMBNAIL_DP),
            height: Dimension::Dp(THUMBNAIL_DP),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        let inside = picture.build(cx);
        cx.set_children(e, &[inside]);
        e
    }
}

/// The line's word for a picture's state.
pub(super) fn state_word(state: ImageState) -> String {
    match state {
        ImageState::Shown => "shown".to_owned(),
        ImageState::Failed(error) => refused(error),
        _ => "loading".to_owned(),
    }
}

/// "refused (<why>)", for a source or a decode refused with `error`.
fn refused(error: ImageError) -> String {
    let why = match error {
        ImageError::TooLarge => "too large",
        ImageError::TooManyPixels => "too many pixels",
        ImageError::Malformed => "malformed",
        ImageError::Unsupported => "not a picture format",
        ImageError::Unavailable => "unavailable",
        ImageError::NotFound => "not found",
        ImageError::Load => "could not load",
        ImageError::Cancelled => "cancelled",
        _ => "other error",
    };
    format!("refused ({why})")
}
