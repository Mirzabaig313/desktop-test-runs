//! One-shot actions the platform carries out for the app: open a link ([`open_url`]), share a
//! text ([`share_text`]), play a haptic ([`haptic`]) and open the app's own settings page
//! ([`open_app_settings`]). Each queues a [`PlatformRequest`], which the host takes with
//! [`App::take_requests`](crate::App::take_requests) and carries out; none answers with a
//! result, so a link that nothing on the device opens fails without an error to the app.
//!
//! The checks that decide what may leave the app are here, so every host applies one rule. All
//! four read [`Env::foreground`](crate::Env::foreground) untracked: in the background the host
//! cannot start another app or show a sheet, so a link, a share and the settings page are
//! refused there ([`ActionError::Background`]) and a haptic is dropped. `Ok` says the request was
//! queued, not that it was carried out: the Apple hosts drop a link, a share or the settings page
//! they take while the app is shown but not active (on the iPhone under a system alert or Control
//! Center, on the Mac behind another app), and the app is not told.
//!
//! The outbox keeps at most one pending request of each of these four kinds: a newer one
//! replaces the older, and a replaced link or text is wiped before it drops. Going to the
//! background drops those still waiting (wiped the same way), so a host never gets one there.
//!
//! Neither a link nor a shared text is ever logged, and their requests' `Debug` prints lengths
//! only.

#[cfg(test)]
mod tests;

use std::fmt;

use crate::text_input::{Outbox, PlatformRequest, outbox, wipe_request};

/// The longest link [`open_url`] takes, in bytes (8 KiB). A longer one is refused with
/// [`ActionError::TooLong`].
pub const MAX_URL_BYTES: usize = 8_192;

/// The longest text [`share_text`] takes, in bytes (64 KiB, UTF-8). A longer one is refused
/// with [`ActionError::TooLong`].
pub const MAX_SHARE_TEXT_BYTES: usize = 65_536;

/// How many requests of one host action's kind wait in the outbox at most: a newer one
/// replaces the older ([`Outbox::replace_kind`]).
pub(crate) const MAX_PENDING_PER_KIND: usize = 1;

/// The link schemes [`open_url`] takes, compared without case. Public so that every host
/// repeats the same list before it opens a link.
pub const URL_SCHEMES: [&str; 4] = ["https", "http", "mailto", "tel"];

/// A haptic, named by what it means; the host picks the platform's own feedback for it.
///
/// Exhaustive: it travels in [`PlatformRequest::Haptic`], and a host must handle a new kind.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Haptic {
    /// A tap on a control.
    Tap,
    /// A long press was recognised.
    LongPress,
    /// The selection moved to another item (a picker's step, a segment).
    Selection,
    /// A switch or check box turned on.
    ToggleOn,
    /// A switch or check box turned off.
    ToggleOff,
    /// An action finished as asked.
    Confirm,
    /// An action was refused or failed.
    Reject,
    /// A drag crossed the point where its action fires (a swipe's or a pull's threshold).
    Threshold,
}

/// Why a host action was refused. Nothing was queued.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionError {
    /// The app is in the background ([`Env::foreground`](crate::Env::foreground) is false),
    /// where the host cannot carry the action out. Also the answer in a runtime with no app.
    Background,
    /// The link or the text is empty.
    Empty,
    /// The link is past [`MAX_URL_BYTES`] or the text past [`MAX_SHARE_TEXT_BYTES`].
    TooLong,
    /// The link holds a byte outside printable ASCII (a space, a control byte, any non-ASCII
    /// byte) or a `\`, or is an `https` or `http` link without `//` and a host; or the text holds
    /// NUL.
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

/// Asks the platform to open `url` with the app that handles it (a browser, a mail or phone
/// app): queues a [`PlatformRequest::OpenUrl`], its scheme in lower case and the rest as
/// written. The whole link, its query and fragment
/// included, goes to that app, so never put a token or a secret in it. A newer link replaces
/// one the host has not taken yet.
///
/// Refused with [`ActionError::Background`] in the background; [`ActionError::Empty`] for an
/// empty link; [`ActionError::TooLong`] past [`MAX_URL_BYTES`]; [`ActionError::BadText`] for a
/// byte outside printable ASCII (0x21 to 0x7E: no space, no control byte, nothing beyond
/// ASCII), for a `\` (no character of a link, and parsers read it apart: `https://a.b\@evil.org/`
/// names `a.b` to one and `evil.org` to another), and for an `https` or `http` link without `//`
/// and a host; and
/// [`ActionError::SchemeNotAllowed`] when the bytes before the first `:`, compared without
/// case, are not one of [`URL_SCHEMES`].
///
/// Percent-encode every character a link may not hold raw. The Apple hosts open only a link that
/// `URL` keeps as written, so a raw `"`, `<`, `>`, `[`, `]`, `^`, backtick, `{`, `|` or `}` after
/// the host, a second `@` before the host, a second `#`, or a `%` without two hex digits is refused
/// there with the platform's refusal feedback.
///
/// `Ok` says the link was queued. The Apple hosts drop it while the app is shown but not active
/// (under a system alert, behind another app's window), and the app is not told.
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
/// [`ActionError`], as above. Nothing is queued then.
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
    // Lower case for every host: a platform may match a scheme by case.
    url[..scheme_len].make_ascii_lowercase();
    queue(&out, PlatformRequest::OpenUrl { url });
    Ok(())
}

/// Asks the platform to show its share sheet with `text`: queues a
/// [`PlatformRequest::ShareText`]. The text goes to the app the user picks, and the sheet's
/// preview shows its start; no platform marks a share sensitive, so share a secret only on the
/// user's explicit action. A newer text replaces one the host has not taken yet, and the
/// replaced text is wiped.
///
/// Refused with [`ActionError::Background`] in the background; [`ActionError::Empty`] for an
/// empty text; [`ActionError::TooLong`] past [`MAX_SHARE_TEXT_BYTES`]; and
/// [`ActionError::BadText`] for a text that holds NUL.
///
/// `Ok` says the text was queued. The Apple hosts drop it while the app is shown but not active
/// (under a system alert, behind another app's window) or while a share is already opening; the app
/// is not told.
///
/// # Errors
///
/// [`ActionError`], as above. Nothing is queued then.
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

/// Asks the platform to play the haptic `kind`: queues a [`PlatformRequest::Haptic`]. Dropped
/// without an error in the background, where nothing is felt. A newer haptic replaces one the
/// host has not taken yet.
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

/// Asks the platform to open this app's own page of the system settings, where the user
/// changes what the app may do (a permission refused for good among them): queues a
/// [`PlatformRequest::OpenAppSettings`], at most one at a time.
///
/// `Ok` says the request was queued. The iPhone's host drops it while the app is shown but not
/// active (under a system alert), and the Mac's always, since macOS has no such page; the app is
/// not told.
///
/// # Errors
///
/// [`ActionError::Background`] in the background. Nothing is queued then.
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

/// Queues `request` in place of the pending request of its kind; the replaced link or text is
/// wiped before it drops.
fn queue(out: &Outbox, request: PlatformRequest) {
    if let Some(replaced) = out.replace_kind(request) {
        wipe_request(replaced);
    }
}

/// Drops the host actions still waiting in `out`, a link's and a share's text wiped: the app
/// went to the background, where the host can carry none out.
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

/// [`open_url`]'s checks of `url`, in its order; the length of its scheme in bytes.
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

/// Whether `rest`, what follows a web link's `scheme:`, is `//` and a host: the authority (up
/// to the first `/`, `?` or `#`), after any user part (up to its last `@`) and before any port,
/// is not empty. An IPv6 host is what lies between `[` and its closing `]`.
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
