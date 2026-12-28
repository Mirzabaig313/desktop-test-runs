//! The Images page: one measured [`virtual_list`] of a hero, the 36 photos as rows of three
//! thumbnails, and cards of the other picture sources and widgets: two pictures bundled in the
//! library, a picture with transparent edges over colour, avatars with photos, illustrations,
//! three photos drawn on a canvas, a picture fetched over the network, and the hostile card of
//! refused files. The photos come from the app's assets (`photos`), decoded
//! by the platform's decoder at the size they are drawn. One tree for both layouts.
//!
//! A build can come without the photos: a desktop program whose assets folder is not beside it.
//! The first photo that is not found then puts one notice in the place of the photos and of the
//! cards that need them, and the rest of the page stays.
//!
//! The page is also a screen of its own, [`lab`], which the lab property's `open=images` starts
//! on for `compare.sh`'s `page:images`: the list at the top of the screen, so a fling moves the
//! thumbnails.

use std::rc::Rc;

use framebind_core::image::ImageError;
use framebind_core::{
    BuildCx, Direction, ElementId, Image, ImageState, LayoutStyle, Signal, View, signal,
};
use framebind_widgets::{Look, RADIUS, SPACE, column, image, notice, row, set_look, virtual_list};

use crate::{Gallery, top_bar};

pub(crate) mod cards;
pub(crate) mod hostile;
pub(crate) mod photos;
pub(crate) mod sources;

use photos::{HERO_LABEL, PER_ROW, PHOTOS};

/// The page's title.
pub(crate) const TITLE: &str = "Images";

/// What a row not yet measured counts as, in dp: a row of three thumbnails on a phone is about
/// this tall.
const ESTIMATE_DP: f32 = 130.0;

/// The hero's width over its height.
const HERO_RATIO: f32 = 16.0 / 9.0;

/// How many rows the thumbnails take.
const THUMBNAIL_ROWS: usize = PHOTOS.len().div_ceil(PER_ROW);

/// The list's rows, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Hero,
    /// In the hero's place, when the photos are not there.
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

/// How many rows the list has.
const PARTS: usize = 1 + THUMBNAIL_ROWS + 7;

/// The rows of a build without the photos: what needs none of them. The avatars show initials.
const PARTS_WITHOUT_PHOTOS: [Part; 6] = [
    Part::NoPhotos,
    Part::Bundled,
    Part::Avatars,
    Part::Illustrations,
    Part::Network,
    Part::Hostile,
];

/// What the page says when the photos are not there.
pub(crate) const NO_PHOTOS: &str = "This build came without its photos: the assets folder is not \
                                    there, or not whole. The pictures below are in the program \
                                    itself.";

impl Part {
    /// The part at list row `index`.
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

/// The page pushed over another one, with Back in its bar.
pub(crate) fn screen(g: Gallery) -> impl View {
    column((top_bar(g, TITLE), list(None))).grow(1.0)
}

/// The page as a screen of its own, with `look` installed: a title and the list, padded by the
/// safe area, with `host` as the network card's picture host. System Back leaves the app.
pub(crate) fn lab(look: Look, host: Option<&'static str>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        set_look(look);
        let safe_area = cx.env().safe_area;
        let root = cx.element();
        crate::bind_fill(cx, root);
        let content = cx.element();
        cx.bind_layout(content, move || LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            padding: safe_area.get(),
            ..LayoutStyle::default()
        });
        // A page with nothing to go back to has the large title, as the gallery's root pages do.
        let title = framebind_widgets::top_bar(TITLE).large().build(cx);
        let page = column((list(host),)).grow(1.0).build(cx);
        cx.set_children(content, &[title, page]);
        cx.set_children(root, &[content]);
        root
    }
}

/// The list, with `host` as the network card's picture host (none: the card sends nothing). The
/// pictures are made once here ([`PageSources`]).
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

/// What the page makes once, in its own scope, and its rows share: a list row built again after
/// a fling reads the same pictures, so it starts no decode and sends no request again.
struct PageSources {
    /// One image for each photo, in `PHOTOS`' order.
    photos: Vec<Option<Image>>,
    /// A photo was not found in the app's assets.
    photos_missing: Signal<bool>,
    network: sources::NetworkPicture,
    hostile: Vec<hostile::HostileRow>,
}

/// The view of list row `part`, 16 dp from the sides with a gap below.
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

/// Sets `missing` when the photo it watches is not found.
fn watch_for_missing(missing: Signal<bool>) -> impl Fn(ImageState) + 'static {
    move |state| {
        if state == ImageState::Failed(ImageError::NotFound) {
            missing.set(true);
        }
    }
}

/// The hero: the photo [`HERO_LABEL`] as wide as the page.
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

/// Row `row_index` of the thumbnails: [`PER_ROW`] square photos side by side.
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

/// A square that shares a row's width with its siblings, holding `view`. The square takes its
/// width from the row and its height from the width; a picture in it, which has no ratio of its
/// own, fills it. The cell carries the ratio, so a refused source's empty box and a picture
/// take the same square.
fn square_cell(view: Box<dyn View>) -> Box<dyn View> {
    Box::new(column((view,)).grow(1.0).aspect_ratio(1.0))
}

/// An empty box of the ratio `ratio`, where a picture whose source was refused would be.
fn empty_box(ratio: f32) -> Box<dyn View> {
    Box::new(column(Vec::<Box<dyn View>>::new()).aspect_ratio(ratio))
}
