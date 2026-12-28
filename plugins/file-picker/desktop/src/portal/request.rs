//! The arguments of the portal's `OpenFile`, and the reading of its `Response`.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};

use framebind_portal::PORTAL_PATH;
use zbus::message::Message;
use zbus::names::UniqueName;
use zbus::{OwnedObjectPath, Variant};

use super::Failure;
use crate::picked_path::PickedPath;

/// Never empty: KDE's portal shows its own "Save File" for an empty title.
const TITLE: &str = "Open File";

const ANY_TYPE: &str = "*/*";

const MIME_FILTER: u32 = 1;

const TOKEN_BYTES: usize = 16;

/// The random part keeps other programs on the bus from guessing the token, as the portal's
/// documentation asks.
pub(super) fn new_token() -> io::Result<String> {
    let mut random = [0; TOKEN_BYTES];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    Ok(format!("framebind_{:032x}", u128::from_ne_bytes(random)))
}

pub(super) fn request_path(caller: &UniqueName<'_>, token: &str) -> Option<OwnedObjectPath> {
    let sender = caller.trim_start_matches(':').replace('.', "_");
    OwnedObjectPath::try_from(format!("{PORTAL_PATH}/request/{sender}/{token}")).ok()
}

/// `OpenFile`'s arguments: the parent window (none), the title and the options. `types` become one
/// filter, which is left out when it takes every file.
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

/// The file a `Response` gives, or `None` when the dialog ended with none.
///
/// The number is 1 when the user cancelled and 2 when the dialog ended in some other way. Both read
/// as closed: GTK's portal answers 2 for the window's close button.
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
