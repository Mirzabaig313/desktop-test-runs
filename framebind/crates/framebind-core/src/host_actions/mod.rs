//! Actions the platform carries out for the app: open a link ([`open_url`]), share a text
//! ([`share_text`]), play a haptic ([`haptic`]) and open the app's settings page
//! ([`open_app_settings`]).
//!
//! Each queues a [`PlatformRequest`] that the host takes with
//! [`App::take_requests`](crate::App::take_requests). The checks on what may leave the app are
//! here, so that all hosts apply the same ones. At most one request of each kind waits, and a newer
//! one replaces it. A link or text that is replaced, or dropped because the app goes to the
//! background, is wiped.

#[cfg(test)]
mod tests;

use std::fmt;

use crate::text_input::{Outbox, PlatformRequest, outbox, wipe_request};

/// The longest link [`open_url`] takes, in bytes.
pub const MAX_URL_BYTES: usize = 8_192;

/// The longest text [`share_text`] takes, in bytes.
pub const MAX_SHARE_TEXT_BYTES: usize = 65_536;

/// A newer request of a kind replaces the waiting one ([`Outbox::replace_kind`]).
pub(crate) const MAX_PENDING_PER_KIND: usize = 1;

/// The link schemes [`open_url`] takes, in any letter case. Hosts check them again before they open
/// a link.
pub const URL_SCHEMES: [&str; 4] = ["https", "http", "mailto", "tel"];

/// A haptic, named by its meaning. The host picks the platform's feedback for it.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Haptic {
    /// A tap on a control.
    Tap,
    /// A long press was recognised.
    LongPress,
    /// The selection moved to another item, for example in a picker.
    Selection,
    /// A switch or checkbox turned on.
    ToggleOn,
    /// A switch or checkbox turned off.
    ToggleOff,
    /// An action succeeded.
    Confirm,
    /// An action was refused or failed.
    Reject,
    /// A drag crossed the point at which its action fires.
    Threshold,
}

/// Why a host action was refused. Nothing was queued.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionError {
    /// The app is in the background ([`Env::foreground`](crate::Env::foreground) is false), or the
    /// runtime has no app.
    Background,
    /// The link or the text is empty.
    Empty,
    /// The link is longer than [`MAX_URL_BYTES`] or the text longer than [`MAX_SHARE_TEXT_BYTES`].
    TooLong,
    /// The link holds a `\` or a byte outside printable ASCII, or is an `https` or `http` link
    /// without a host. Or the text holds a NUL.
    BadText,
    /// The link's scheme is not one of [`URL_SCHEMES`], or it has none.
    SchemeNotAllowed,
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ActionError::Background => "the app is in the background",
            ActionError::Empty => "the link or text is empty",
            ActionError::TooLong => "the link or text is longer than the limit",
            ActionError::BadText => "the link or text holds a character it may not hold",
            ActionError::SchemeNotAllowed => "the link's scheme is not allowed",
        })
    }
}

impl std::error::Error for ActionError {}

/// Asks the platform to open `url` in the app that handles it, such as a browser or a mail app.
/// That app gets the whole link, so never put a token or a secret in it.
///
/// A newer link replaces one that the host has not taken yet. `Ok` means that the link was queued.
/// The app is not told when nothing opens it. The Apple hosts drop it while the app is shown but
/// not active, for example under a system alert.
///
/// Percent-encode every character that a link may not hold as it is. The Apple hosts refuse a link
/// that `URL` would change, such as one with a raw `"`, `<`, `[` or `|` after the host, a second
/// `#`, or a `%` without two hex digits.
///
/// ```
/// use framebind_core::{ActionError, open_url};
///
/// /// Call it from a handler.
/// fn open_help() -> Result<(), ActionError> {
///     open_url("https://example.com/help")?;
///     Ok(())
/// }
/// ```
///
/// # Errors
///
/// - [`ActionError::Background`] in the background.
/// - [`ActionError::Empty`] for an empty link.
/// - [`ActionError::TooLong`] past [`MAX_URL_BYTES`].
/// - [`ActionError::BadText`] for a byte outside 0x21 to 0x7E, for a `\`, and for an `https` or
///   `http` link without `//` and a host. Parsers disagree on a `\`: in `https://a.b\@evil.org/`
///   one reads the host `a.b` and another `evil.org`.
/// - [`ActionError::SchemeNotAllowed`] for a scheme that is not one of [`URL_SCHEMES`].
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn open_url(url: &str) -> Result<(), ActionError> {
    let out = outbox();
    if !out.in_foreground() {
        return Err(ActionError::Background);
    }
    let scheme_len = check_url(url)?;
    let mut url = url.to_owned();
    // Some platforms match a scheme by case.
    url[..scheme_len].make_ascii_lowercase();
    queue(&out, PlatformRequest::OpenUrl { url });
    Ok(())
}

/// Asks the platform to show its share sheet with `text`. The app that the user picks gets the
/// text, and the sheet shows the start of it. No platform treats a share as sensitive, so share a
/// secret only when the user asks for it.
///
/// A newer text replaces one that the host has not taken yet, which is wiped. `Ok` means that the
/// text was queued. The Apple hosts drop it while the app is shown but not active or while another
/// share is opening.
///
/// # Errors
///
/// - [`ActionError::Background`] in the background.
/// - [`ActionError::Empty`] for an empty text.
/// - [`ActionError::TooLong`] past [`MAX_SHARE_TEXT_BYTES`].
/// - [`ActionError::BadText`] for a text with a NUL.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn share_text(text: &str) -> Result<(), ActionError> {
    let out = outbox();
    if !out.in_foreground() {
        return Err(ActionError::Background);
    }
    if text.is_empty() {
        return Err(ActionError::Empty);
    }
    if text.len() > MAX_SHARE_TEXT_BYTES {
        return Err(ActionError::TooLong);
    }
    if text.contains('\0') {
        return Err(ActionError::BadText);
    }
    queue(
        &out,
        PlatformRequest::ShareText {
            text: text.to_owned(),
        },
    );
    Ok(())
}

/// Asks the platform to play the haptic `kind`. Does nothing in the background. A newer haptic
/// replaces one that the host has not taken yet.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn haptic(kind: Haptic) {
    let out = outbox();
    if out.in_foreground() {
        queue(&out, PlatformRequest::Haptic(kind));
    }
}

/// Asks the platform to open the app's page in the system settings, where the user can grant a
/// permission that was refused for good.
///
/// `Ok` means that the request was queued. The iPhone's host drops it while the app is shown but
/// not active. The Mac's host always drops it, because macOS has no such page.
///
/// # Errors
///
/// [`ActionError::Background`] in the background.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn open_app_settings() -> Result<(), ActionError> {
    let out = outbox();
    if !out.in_foreground() {
        return Err(ActionError::Background);
    }
    queue(&out, PlatformRequest::OpenAppSettings);
    Ok(())
}

/// Queues `request` and wipes the one of its kind that it replaces.
fn queue(out: &Outbox, request: PlatformRequest) {
    if let Some(replaced) = out.replace_kind(request) {
        wipe_request(replaced);
    }
}

/// Drops the waiting host actions and wipes their texts. For an app that goes to the background.
pub(crate) fn drop_pending(out: &Outbox) {
    out.drop_where(|r| {
        matches!(
            r,
            PlatformRequest::OpenUrl { .. }
                | PlatformRequest::ShareText { .. }
                | PlatformRequest::Haptic(_)
                | PlatformRequest::OpenAppSettings
        )
    });
}

/// The checks of [`open_url`]. Returns the length of the scheme in bytes.
fn check_url(url: &str) -> Result<usize, ActionError> {
    if url.is_empty() {
        return Err(ActionError::Empty);
    }
    if url.len() > MAX_URL_BYTES {
        return Err(ActionError::TooLong);
    }
    if !url
        .bytes()
        .all(|b| (0x21..=0x7e).contains(&b) && b != b'\\')
    {
        return Err(ActionError::BadText);
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return Err(ActionError::SchemeNotAllowed);
    };
    if !URL_SCHEMES.iter().any(|s| s.eq_ignore_ascii_case(scheme)) {
        return Err(ActionError::SchemeNotAllowed);
    }
    let web = ["https", "http"]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(scheme));
    if web && !has_host(rest) {
        return Err(ActionError::BadText);
    }
    Ok(scheme.len())
}

/// Whether `rest`, the part of a web link after `scheme:`, is `//` and a host. A user part before
/// an `@` and a port do not count as one. An IPv6 host is in brackets.
fn has_host(rest: &str) -> bool {
    let Some(after) = rest.strip_prefix("//") else {
        return false;
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split_once(']').map_or("", |(inside, _)| inside),
        None => host.split(':').next().unwrap_or_default(),
    };
    !host.is_empty()
}
