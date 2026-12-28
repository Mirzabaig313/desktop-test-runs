//! The hostile card: files that the decoder must refuse and asset paths that the image source must
//! refuse.
//!
//! The files are made in code from one good picture, which is the first row. On Linux and Windows a
//! HEIF photo is one more row, since the desktop decoder does not read that format.

use std::rc::Rc;

use framebind_core::image::{ImageError, MAX_ASSET_PATH_BYTES};
use framebind_core::{
    Align, BuildCx, Dimension, ElementId, Image, ImageState, LayoutStyle, Signal, View, signal,
};
use framebind_widgets::{ColorRole, RADIUS, SPACE, card, column, image, row, text};

use super::photos;
use crate::card_header;

/// A PNG with transparency.
pub(crate) const FIXTURE: &[u8] =
    include_bytes!("../../../../android/gallery/src/main/assets/images/carnival-mask.png");

#[cfg(any(target_os = "linux", target_os = "windows"))]
const HEIF: Option<(&str, &[u8])> = Some((
    "HEIF",
    include_bytes!("../../../../android/gallery/src/main/assets/images/mountain-lake.heic"),
));
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
const HEIF: Option<(&str, &[u8])> = None;

/// Where a PNG keeps its width and height: after the signature and the `IHDR` chunk's length and
/// type.
pub(crate) const PNG_SIDES_AT: usize = 16;

const THUMBNAIL_DP: f32 = 48.0;

pub(crate) const FIXTURE_NAME: &str = "The file itself";

pub(crate) const PATH_NAMES: [&str; 3] = ["Path that climbs", "Absolute path", "Path too long"];

pub(crate) struct HostileFile {
    pub(crate) name: &'static str,
    pub(crate) bytes: Vec<u8>,
}

/// The hostile files made from `fixture`, whose width and height are the 8 bytes at `sides_at`.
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

/// In the order of [`PATH_NAMES`]. The long one is one byte over [`MAX_ASSET_PATH_BYTES`].
pub(crate) fn refused_paths() -> [String; 3] {
    let file = photos::path("puppy.png");
    let folder = format!("{}/", photos::FOLDER);
    let long = format!(
        "{folder}{}",
        "a".repeat(MAX_ASSET_PATH_BYTES + 1 - folder.len())
    );
    [format!("../{file}"), format!("/{file}"), long]
}

/// One row: a picture's source and the word for its state.
#[derive(Clone)]
pub(crate) struct HostileRow {
    name: &'static str,
    source: Result<Image, ImageError>,
    state: Signal<String>,
}

/// The card's rows. The page makes them once, so a list row built again starts no second decode.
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

pub(crate) fn files_card(rows: &[HostileRow]) -> impl View + use<> {
    let mut lines: Vec<Box<dyn View>> = vec![Box::new(card_header("Hostile files", "refused"))];
    lines.extend(
        rows.iter()
            .map(|r| Box::new(picture_row(r.clone())) as Box<dyn View>),
    );
    card(lines)
}

/// The picture, or a placeholder when the source was refused, beside the line with its state.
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
        // The image widget's own placeholder colour.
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

pub(super) fn state_word(state: ImageState) -> String {
    match state {
        ImageState::Shown => "shown".to_owned(),
        ImageState::Failed(error) => refused(error),
        _ => "loading".to_owned(),
    }
}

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
