//! Pictures drawn on a canvas with `Painter::image`, and a picture fetched through the HTTPS
//! plugin.

use std::borrow::Cow;

use framebind_core::image::ImageError;
use framebind_core::{
    BuildCx, Dimension, ElementId, Image, ImageFit, ImageState, LayoutStyle, PaintRect, Role,
    Semantics, Signal, View, signal,
};
use framebind_plugin_https::image_loader;
use framebind_widgets::{ColorRole, RADIUS, SPACE, card, column, image, text};
use zeroize::Zeroizing;

use super::hostile::state_word;
use super::photos;
use crate::card_header;
use crate::plugins::https::client;

const CANVAS_DP: f32 = 120.0;

pub(crate) const CANVAS_PHOTOS: [&str; 3] = ["Canyon", "Ocean waves", "Forest"];

const CANVAS_LABEL: &str = "Canyon, ocean waves and forest, drawn on a canvas";

/// The path the network card asks its host for.
pub(crate) const NETWORK_PATH: &str = "/images/mountain-lake.heic";

pub(crate) fn network_path(reads_heif: bool) -> Cow<'static, str> {
    photos::file_on(NETWORK_PATH, reads_heif)
}

pub(crate) const NO_HOST: &str = "No picture host: nothing is sent";

/// Three photos painted by one canvas, each a third of its width.
pub(crate) fn canvas_card(shown: &[Option<Image>]) -> impl View + use<> {
    let pictures: Vec<Image> = CANVAS_PHOTOS
        .iter()
        .filter_map(|label| photos::index_of(label).and_then(|i| shown[i].clone()))
        .collect();
    let canvas = move |cx: &mut BuildCx| -> ElementId {
        let style = LayoutStyle {
            height: Dimension::Dp(CANVAS_DP),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        let pictures = pictures.clone();
        let c = cx.canvas(style, move |p| {
            let (w, h) = p.size();
            let gap = SPACE.s;
            let count = pictures.len().max(1) as f32;
            let side = (w - gap * (count - 1.0)) / count;
            for (i, picture) in pictures.iter().enumerate() {
                let x = i as f32 * (side + gap);
                let rect = PaintRect::new(x, 0.0, side, h);
                p.image(picture, rect, [RADIUS.m; 4], ImageFit::Cover);
            }
        });
        cx.bind_semantics(c, || Semantics {
            role: Role::Image,
            label: Some(CANVAS_LABEL.to_owned()),
            ..Semantics::default()
        });
        c
    };
    card((card_header("Canvas", "Painter::image"), canvas))
}

/// Not the hero's label, which `scripts/compare.sh` looks for.
pub(crate) const NETWORK_LABEL: &str = "Mountain by a lake, over the network";

/// The network card's picture and state. Made once for the page, so a list row built again sends no
/// second request. Without a host there is no picture.
#[derive(Clone)]
pub(crate) struct NetworkPicture {
    host: Option<&'static str>,
    picture: Option<Result<Image, ImageError>>,
    state: Signal<String>,
}

impl NetworkPicture {
    pub(crate) fn new(host: Option<&'static str>) -> NetworkPicture {
        let picture = host.map(|host| {
            client(host)
                .ok_or(ImageError::Unavailable)
                .and_then(|https| {
                    // No user agent of its own, so the platform's default is sent.
                    let path = network_path(photos::READS_HEIF);
                    let url = Zeroizing::new(format!("https://{host}{path}"));
                    image_loader(&https, url, None)
                })
        });
        let first = match &picture {
            Some(Err(error)) => state_word(ImageState::Failed(*error)),
            _ => "loading".to_owned(),
        };
        NetworkPicture {
            host,
            picture,
            state: signal(first),
        }
    }
}

/// The picture and its state, or a line that says nothing is sent.
pub(crate) fn network_card(network: &NetworkPicture) -> impl View + use<> {
    let NetworkPicture {
        host,
        picture,
        state,
    } = network.clone();
    let header = card_header("Network", host.unwrap_or("no host"));
    let line = move || text(move || format!("Picture: {}", state.get()));
    let body: Box<dyn View> = match picture {
        None => Box::new(text(NO_HOST).color(ColorRole::OnSurfaceMuted)),
        Some(Ok(picture)) => Box::new(
            column((
                image(picture)
                    .aspect_ratio(16.0 / 9.0)
                    .radius(RADIUS.m)
                    .label(NETWORK_LABEL)
                    .on_state(move |s| state.set(state_word(s))),
                line(),
            ))
            .gap(SPACE.s),
        ),
        Some(Err(_)) => Box::new(line()),
    };
    card((header, body))
}
