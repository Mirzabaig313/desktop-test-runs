use std::fmt;

use framebind_core::Image;
use framebind_core::image::{ImageError, MAX_ENCODED_IMAGE_BYTES, Zeroizing};
use framebind_core::plugin::CancelToken;

use crate::limits::{MAX_BODY_BYTES, MAX_HEADER_BYTES};
use crate::request::{self, Method, Request};
use crate::{Https, HttpsError};

const USER_AGENT: &str = "User-Agent";

// A body the client accepts is always within the image cache's cap.
const _: () = assert!(MAX_BODY_BYTES <= MAX_ENCODED_IMAGE_BYTES);

/// Makes an [`Image`] that is fetched with a `GET` of `url` through `https`.
///
/// The URL alone is the image's key. Two images of one URL share one picture, and whichever loader
/// made it first fetches it. A later image of that URL shows that picture, even when its `https` or
/// `user_agent` differs. The picture is fetched again when the image cache no longer has it.
/// Nothing is kept on disk. The URL is wiped when the last clone of the image drops, and no `Debug`
/// shows it.
///
/// `user_agent` is sent as the `User-Agent` header. With `None` the platform adds its own. On
/// Android that one names the device's model and build. A picture that needs another header, such
/// as `Authorization`, is fetched with `Image::from_loader` and the app's own `Https::send`.
///
/// Only a status of 200 to 299 gives a picture. A body over the client's `max_body_bytes` is
/// `ImageError::TooLarge`, a cancelled fetch `ImageError::Cancelled`, and any other status or error
/// `ImageError::Load`. A failed picture is not fetched again while a clone of its image lives. To
/// try again, drop every clone and make a new image.
///
/// # Errors
///
/// `ImageError::Malformed` when `user_agent` holds a byte outside printable ASCII and tab, or is
/// longer than `MAX_HEADER_BYTES` less the 10 bytes of the name `User-Agent`.
/// `ImageError::TooLarge` when `url` is over
/// [`MAX_IMAGE_KEY_BYTES`](framebind_core::image::MAX_IMAGE_KEY_BYTES). `url` is wiped either way.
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

/// Whether the request check accepts `value` as the only header.
fn is_user_agent(value: &str) -> bool {
    USER_AGENT.len() + value.len() <= MAX_HEADER_BYTES && request::is_header_value(value.as_bytes())
}

pub(crate) struct NetworkLoader {
    https: Https,
    url: Zeroizing<String>,
    user_agent: Option<String>,
}

impl NetworkLoader {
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

    fn fetch(&self, cancel: &CancelToken) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        fetch(&self.https, &self.url, self.user_agent.as_deref(), cancel)
    }
}

/// Never shows the URL.
impl fmt::Debug for NetworkLoader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkLoader")
            .field("https", &self.https)
            .field("url_len", &self.url.len())
            .field("user_agent", &self.user_agent.is_some())
            .finish()
    }
}

/// The body of a 2xx reply, or the error as [`image_loader`] maps it.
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

fn image_error(error: HttpsError) -> ImageError {
    match error {
        HttpsError::Cancelled => ImageError::Cancelled,
        HttpsError::TooLarge => ImageError::TooLarge,
        _ => ImageError::Load,
    }
}
