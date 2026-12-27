//! What goes to the portal's `OpenFile` and what its `Response` may say.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};

use framebind_portal::PORTAL_PATH;
use zbus::message::Message;
use zbus::names::UniqueName;
use zbus::{OwnedObjectPath, Variant};

use super::Failure;
use crate::picked_path::PickedPath;

/// The dialog's title. An empty one is no better: KDE's portal shows its own "Save File" for it.
const TITLE: &str = "Open File";

/// The type that offers every file.
const ANY_TYPE: &str = "*/*";

/// The kind of a filter given as a MIME type.
const MIME_FILTER: u32 = 1;

/// The bytes of a token's random part.
const TOKEN_BYTES: usize = 16;

/// The random part keeps the token from being guessed by other programs on the bus, as the
/// portal's page asks.
pub(super) fn new_token() -> io::Result<String> {
    let mut random = [0; TOKEN_BYTES];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    Ok(format!("framebind_{:032x}", u128::from_ne_bytes(random)))
}

/// The path the portal gives the request of `caller` with `token`.
pub(super) fn request_path(caller: &UniqueName<'_>, token: &str) -> Option<OwnedObjectPath> {
    let sender = caller.trim_start_matches(':').replace('.', "_");
    OwnedObjectPath::try_from(format!("{PORTAL_PATH}/request/{sender}/{token}")).ok()
}

/// `OpenFile`'s arguments: the parent window (none), the title and the options, which offer
/// `types` as one filter. A filter that takes every file is left out.
pub(super) fn open_arguments<'a>(
    types: &[&'a str],
    token: &'a str,
) -> (
    &'static str,
    &'static str,
    HashMap<&'static str, Variant<'a>>,
) {
    let mut options = HashMap::from([
        ("handle_token", Variant::from(token)),
        ("modal", Variant::from(true)),
        ("multiple", Variant::from(false)),
    ]);
    if !types.is_empty() && !types.contains(&ANY_TYPE) {
        let patterns: Vec<(u32, &str)> = types.iter().map(|each| (MIME_FILTER, *each)).collect();
        let filters = vec![(types.join(", "), patterns)];
        options.insert("filters", Variant::from(filters));
    }
    ("", TITLE, options)
}

/// The file a `Response` gives; `None` when the dialog ended with none.
///
/// Its number is 1 when the user cancelled and 2 when the dialog "was ended in some other way".
/// Both read as closed: GTK's portal (`src/filechooser.c`, 1.15.3) answers 2 for the window's close
/// button, and after a fault of the portal's own the dialog is gone too, with no file picked.
///
/// # Errors
///
/// Unreadable for any other number, any number of URIs but one, a URI that names no local file, and
/// a body of another shape.
pub(super) fn read_response(response: &Message) -> Result<Option<PickedPath>, Failure> {
    let body = response.body();
    let (ending, results) = body
        .deserialize::<(u32, HashMap<&str, Variant<'_>>)>()
        .map_err(|_| Failure::Unreadable)?;
    match ending {
        0 => match results.get("uris") {
            Some(Variant::Array(uris)) => match uris.inner() {
                [Variant::Str(uri)] => PickedPath::from_uri(uri)
                    .map(Some)
                    .ok_or(Failure::Unreadable),
                _ => Err(Failure::Unreadable),
            },
            _ => Err(Failure::Unreadable),
        },
        1 | 2 => Ok(None),
        _ => Err(Failure::Unreadable),
    }
}
