//! Two more ways a picture reaches the Images page: drawn on a canvas through
//! `Painter::image`, and fetched over the network through the HTTPS plugin's image loader.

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

/// The canvas's height, in dp.
const CANVAS_DP: f32 = 120.0;

/// The photos the canvas draws, side by side.
pub(crate) const CANVAS_PHOTOS: [&str; 3] = ["Canyon", "Ocean waves", "Forest"];

/// The canvas's label for screen readers.
const CANVAS_LABEL: &str = "Canyon, ocean waves and forest, drawn on a canvas";

/// The picture the network card asks the host for: a path on the measure server. The Compose twin's
/// tests read this line.
pub(crate) const NETWORK_PATH: &str = "/images/mountain-lake.heic";

/// [`NETWORK_PATH`] for a system that reads HEIF or not.
pub(crate) fn network_path(reads_heif: bool) -> Cow<'static, str> {
    photos::file_on(NETWORK_PATH, reads_heif)
}

/// The network card's line when the page has no picture host.
pub(crate) const NO_HOST: &str = "No picture host: nothing is sent";

/// The canvas card: three photos painted by one canvas, each a third of its width with rounded
/// corners, over the fill colour.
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

/// The network picture's label: its own, so the hero's label stays the one `compare.sh` finds.
pub(crate) const NETWORK_LABEL: &str = "Mountain by a lake, over the network";

/// The network card's picture and its state, made once for the page, in its scope (the state is
/// a signal), so a rebuild of the card's list row shows the same picture and sends no request
/// again. With no host there is no client and no picture.
#[derive(Clone)]
pub(crate) struct NetworkPicture {
    host: Option<&'static str>,
    picture: Option<Result<Image, ImageError>>,
    state: Signal<String>,
}

impl NetworkPicture {
    /// The picture at [`network_path`] on `host`, through the HTTPS plugin, or nothing with no host.
    pub(crate) fn new(host: Option<&'static str>) -> NetworkPicture {
        let picture = host.map(|host| {
            client(host)
                .ok_or(ImageError::Unavailable)
                .and_then(|https| {
                    // No user agent of its own: the platform's default, as the Compose twin's
                    // `HttpsURLConnection` sends.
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

/// The network card: `network`'s picture and its state, or with no host a line that says nothing
/// is sent.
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
