//! The Images page: a [`virtual_list`] of photos from the app's assets, and a card for every other
//! source of a picture.
//!
//! A desktop program can run without its assets folder. The first photo that is not found then
//! replaces the photos with a notice.

use std::rc::Rc;

use framebind_core::image::ImageError;
use framebind_core::{
    BuildCx, Direction, ElementId, Image, ImageState, LayoutStyle, Signal, View, signal,
};
use framebind_widgets::{Look, RADIUS, SPACE, column, image, notice, row, virtual_list};

use crate::{Gallery, lone_screen, top_bar};

pub(crate) mod cards;
pub(crate) mod hostile;
pub(crate) mod photos;
pub(crate) mod sources;

use photos::{HERO_LABEL, PER_ROW, PHOTOS};

pub(crate) const TITLE: &str = "Images";

/// The height in dp that a row counts as until it is measured.
const ESTIMATE_DP: f32 = 130.0;

/// Width over height.
const HERO_RATIO: f32 = 16.0 / 9.0;

const THUMBNAIL_ROWS: usize = PHOTOS.len().div_ceil(PER_ROW);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Hero,
    /// In the hero's place, when the photos are missing.
    NoPhotos,
    Thumbnails(usize),
    Bundled,
    TransparentEdges,
    Avatars,
    Illustrations,
    Canvas,
    Network,
    Hostile,
}

const PARTS: usize = 1 + THUMBNAIL_ROWS + 7;

/// The rows that need no photo from the assets. The avatars show initials.
const PARTS_WITHOUT_PHOTOS: [Part; 6] = [
    Part::NoPhotos,
    Part::Bundled,
    Part::Avatars,
    Part::Illustrations,
    Part::Network,
    Part::Hostile,
];

pub(crate) const NO_PHOTOS: &str = "This build came without its photos: the assets folder is not \
                                    there, or not whole. The pictures below are in the program \
                                    itself.";

impl Part {
    fn at(index: usize) -> Part {
        match index {
            0 => Part::Hero,
            i if i <= THUMBNAIL_ROWS => Part::Thumbnails(i - 1),
            i => match i - THUMBNAIL_ROWS {
                1 => Part::Bundled,
                2 => Part::TransparentEdges,
                3 => Part::Avatars,
                4 => Part::Illustrations,
                5 => Part::Canvas,
                6 => Part::Network,
                _ => Part::Hostile,
            },
        }
    }
}

pub(crate) fn screen(g: Gallery) -> impl View {
    column((top_bar(g, TITLE), list(None))).grow(1.0)
}

/// The page as a screen of its own, for a start with `open=images`. `host` is where the network
/// card gets its picture.
pub(crate) fn lab(look: Look, host: Option<&'static str>) -> impl View {
    lone_screen(look, move |cx| {
        // A page with nothing to go back to has the large title.
        let title = framebind_widgets::top_bar(TITLE).large().build(cx);
        let page = column((list(host),)).grow(1.0).build(cx);
        vec![title, page]
    })
}

/// Without a `host` the network card sends nothing.
fn list(host: Option<&'static str>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let page = Rc::new(PageSources {
            photos: photos::images(),
            photos_missing: signal(false),
            network: sources::NetworkPicture::new(host),
            hostile: hostile::rows(hostile::FIXTURE, hostile::PNG_SIDES_AT),
        });
        let root = cx.element();
        cx.bind_layout(root, || LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            ..LayoutStyle::default()
        });
        cx.bind_children(root, move |cx| {
            let page = Rc::clone(&page);
            let list = if page.photos_missing.get() {
                virtual_list(
                    || PARTS_WITHOUT_PHOTOS.len(),
                    ESTIMATE_DP,
                    move |index| part(PARTS_WITHOUT_PHOTOS[index], &page),
                )
            } else {
                virtual_list(
                    || PARTS,
                    ESTIMATE_DP,
                    move |index| part(Part::at(index), &page),
                )
            };
            vec![list.measured().build(cx)]
        });
        root
    }
}

/// Made once and shared by the rows, so a row built again starts no second decode or request.
struct PageSources {
    /// In the order of `PHOTOS`.
    photos: Vec<Option<Image>>,
    photos_missing: Signal<bool>,
    network: sources::NetworkPicture,
    hostile: Vec<hostile::HostileRow>,
}

fn part(part: Part, page: &PageSources) -> Box<dyn View> {
    let shown = &page.photos[..];
    let view: Box<dyn View> = match part {
        Part::Hero => hero(shown, page.photos_missing),
        Part::NoPhotos => Box::new(notice(NO_PHOTOS)),
        Part::Thumbnails(row_index) => {
            Box::new(thumbnail_row(row_index, shown, page.photos_missing))
        }
        Part::Bundled => Box::new(cards::bundled()),
        Part::TransparentEdges => Box::new(cards::transparent_edges(shown)),
        Part::Avatars => Box::new(cards::avatars(shown)),
        Part::Illustrations => Box::new(cards::illustrations()),
        Part::Canvas => Box::new(sources::canvas_card(shown)),
        Part::Network => Box::new(sources::network_card(&page.network)),
        Part::Hostile => Box::new(hostile::files_card(&page.hostile)),
    };
    Box::new(column((view,)).padding_xy(SPACE.l, SPACE.xs))
}

fn watch_for_missing(missing: Signal<bool>) -> impl Fn(ImageState) + 'static {
    move |state| {
        if state == ImageState::Failed(ImageError::NotFound) {
            missing.set(true);
        }
    }
}

fn hero(shown: &[Option<Image>], missing: Signal<bool>) -> Box<dyn View> {
    match photos::index_of(HERO_LABEL).and_then(|i| shown[i].clone()) {
        Some(picture) => Box::new(
            image(picture)
                .aspect_ratio(HERO_RATIO)
                .radius(RADIUS.l)
                .label(HERO_LABEL)
                .on_state(watch_for_missing(missing)),
        ),
        None => empty_box(HERO_RATIO),
    }
}

/// [`PER_ROW`] square photos side by side.
fn thumbnail_row(
    row_index: usize,
    shown: &[Option<Image>],
    missing: Signal<bool>,
) -> impl View + use<> {
    let cells: Vec<Box<dyn View>> = (row_index * PER_ROW..(row_index + 1) * PER_ROW)
        .map(|i| {
            let thumbnail: Box<dyn View> = match (PHOTOS.get(i), shown.get(i).cloned().flatten()) {
                (Some(photo), Some(picture)) => Box::new(
                    image(picture)
                        .radius(RADIUS.s)
                        .label(photo.label)
                        .on_state(watch_for_missing(missing)),
                ),
                _ => empty_box(1.0),
            };
            square_cell(thumbnail)
        })
        .collect();
    row(cells).gap(SPACE.s)
}

/// A square holding `view`, which shares a row's width with its siblings. The cell carries the
/// ratio, so a picture and an empty box take the same space.
fn square_cell(view: Box<dyn View>) -> Box<dyn View> {
    Box::new(column((view,)).grow(1.0).aspect_ratio(1.0))
}

/// Stands in for a picture whose source was refused.
fn empty_box(ratio: f32) -> Box<dyn View> {
    Box::new(column(Vec::<Box<dyn View>>::new()).aspect_ratio(ratio))
}
