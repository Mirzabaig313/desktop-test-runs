//! Network pictures: [`image_loader`], an `Image` whose loader fetches the picture's encoded
//! bytes with `Https::send` and hands them to the image cache.

use std::fmt;

use framebind_core::Image;
use framebind_core::image::{ImageError, MAX_ENCODED_IMAGE_BYTES, Zeroizing};
use framebind_core::plugin::CancelToken;

use crate::limits::{MAX_BODY_BYTES, MAX_HEADER_BYTES};
use crate::request::{self, Method, Request};
use crate::{Https, HttpsError};

/// The header the app's `user_agent` goes in.
const USER_AGENT: &str = "User-Agent";

// Every client's `max_body_bytes` is at most `MAX_BODY_BYTES`, so a body the client accepts is
// within the image cache's cap.
const _: () = assert!(MAX_BODY_BYTES <= MAX_ENCODED_IMAGE_BYTES);

/// A network picture: an [`Image`] whose loader sends a `GET` of `url` through `https`, with
/// the image job's cancel token, and gives the reply's body to the image cache as the encoded
/// bytes.
///
/// The URL alone is the image's key, compared whole with every other loader's key in the app:
/// two images of one URL share one picture, whichever loader made it first fetches it, and a
/// later image of that URL with another `https` or `user_agent`, or an `Image::from_loader` of
/// the same key, shows that picture with no fetch of its own. The URL is copied into the key and
/// kept by the loader, which sends it again each time the image cache reads the picture from its
/// source again (after its texture is lost, or after the cache let it go), unless the cache kept
/// its encoded bytes (`App::set_keep_pictures_in_background`); every copy is wiped when the last
/// clone of the image drops, and no `Debug` shows it. Nothing is kept on disk.
///
/// With `Some(user_agent)`, every fetch sends it as the request's `User-Agent` header. With
/// `None`, the request carries no header and the platform half's stack adds its own: on Android
/// that is a `User-Agent` naming the device's model and build (`Dalvik/2.1.0 (Linux; U; Android
/// <version>; <model> Build/<id>)`), sent to the picture's host. A picture that needs another
/// header (an `Authorization` header) is fetched with `Image::from_loader` and the app's own
/// `Https::send`. The fetch runs on an image pool thread and holds it until the reply, the
/// client's deadline or a cancel.
///
/// What a fetch answers: a status of 200 to 299 gives the body as the encoded bytes; any other
/// status is `ImageError::Load`. `HttpsError::Cancelled` is `ImageError::Cancelled`, and
/// `HttpsError::TooLarge` is `ImageError::TooLarge`: the platform half reports a body over the
/// client's `max_body_bytes` that way, as the channel does a message over its limit. A reply
/// that carries a body over the cap anyway is refused whole by the reply decoder
/// (`HttpsError::Malformed`), so it is `ImageError::Load`, as is every other `HttpsError`, a
/// refused URL among them. A failed picture is not fetched again while any clone of its image
/// lives: to try again, drop every clone and make a new image, which fetches from the next frame
/// that draws it.
///
/// # Errors
///
/// `ImageError::Malformed` when `user_agent` holds a byte outside printable ASCII and tab, or is
/// longer than `MAX_HEADER_BYTES` less the 10 bytes of the name `User-Agent`;
/// `ImageError::TooLarge` when `url` is over
/// [`MAX_IMAGE_KEY_BYTES`](framebind_core::image::MAX_IMAGE_KEY_BYTES). `url` is wiped either
/// way.
pub fn image_loader(
    https: &Https,
    url: Zeroizing<String>,
    user_agent: Option<&str>,
) -> Result<Image, ImageError> {
    if user_agent.is_some_and(|value| !is_user_agent(value)) {
        return Err(ImageError::Malformed);
    }
    let key = Zeroizing::new(url.as_bytes().to_vec());
    let loader = NetworkLoader::new(https, url, user_agent);
    Image::from_loader(&*key, move |cancel: &CancelToken| loader.fetch(cancel))
}

/// Whether `value` is a `User-Agent` value the request check accepts as the request's only
/// header: printable ASCII and tab, with the name, within `MAX_HEADER_BYTES`.
fn is_user_agent(value: &str) -> bool {
    USER_AGENT.len() + value.len() <= MAX_HEADER_BYTES && request::is_header_value(value.as_bytes())
}

/// The client, the URL and the `User-Agent` a network picture's loader keeps; the URL is wiped
/// on drop.
pub(crate) struct NetworkLoader {
    https: Https,
    url: Zeroizing<String>,
    user_agent: Option<String>,
}

impl NetworkLoader {
    /// A loader of `url` through a clone of `https`, sending `user_agent` when it is `Some`.
    pub(crate) fn new(
        https: &Https,
        url: Zeroizing<String>,
        user_agent: Option<&str>,
    ) -> NetworkLoader {
        NetworkLoader {
            https: https.clone(),
            url,
            user_agent: user_agent.map(str::to_owned),
        }
    }

    /// One fetch of the picture.
    fn fetch(&self, cancel: &CancelToken) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        fetch(&self.https, &self.url, self.user_agent.as_deref(), cancel)
    }
}

/// The client's `Debug`, the URL's length and whether a `User-Agent` is set; never the URL.
impl fmt::Debug for NetworkLoader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkLoader")
            .field("https", &self.https)
            .field("url_len", &self.url.len())
            .field("user_agent", &self.user_agent.is_some())
            .finish()
    }
}

/// A `GET` of `url` through `https` with `cancel`, with `user_agent` as its `User-Agent` when it
/// is `Some`: the body of a 2xx reply, or the error as [`image_loader`] maps it. The request's
/// copy of the URL is wiped once it is encoded.
pub(crate) fn fetch(
    https: &Https,
    url: &Zeroizing<String>,
    user_agent: Option<&str>,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let mut request = Request::new(Method::Get, url.clone());
    if let Some(value) = user_agent {
        request = request.header(USER_AGENT, Zeroizing::new(value.to_owned()));
    }
    let response = https.send(request, cancel).map_err(image_error)?;
    if !(200..=299).contains(&response.status()) {
        return Err(ImageError::Load);
    }
    Ok(response.into_body())
}

/// An `HttpsError` as the image cache reads it.
fn image_error(error: HttpsError) -> ImageError {
    match error {
        HttpsError::Cancelled => ImageError::Cancelled,
        HttpsError::TooLarge => ImageError::TooLarge,
        _ => ImageError::Load,
    }
}
