//! The text WinHTTP takes: the server, the path and the headers of a checked request as UTF-16,
//! and the check that the URL it made of them is the one the half checked. Every copy is wiped
//! when it drops, and made in a buffer of its exact length, so no partial one is freed unwiped.

use std::ffi::CStr;

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};
use zeroize::Zeroizing;

use super::settings::is_get;

/// UTF-16 text that may hold a secret.
pub(crate) type WideText = Zeroizing<Vec<u16>>;

const SCHEME: &str = "https://";
/// The port a URL names by naming none.
const HTTPS_PORT: u32 = 443;

/// The server and the path of a request, each NUL-terminated. They are cut from the checked URL,
/// so no URL parser of the platform's reads it.
pub(crate) struct Target {
    pub(crate) host: WideText,
    pub(crate) port: u16,
    /// The path and the query, as the URL holds them.
    pub(crate) path: WideText,
}

impl Target {
    /// A target for a request that is never sent.
    #[cfg(target_os = "windows")]
    pub(crate) fn unsent() -> Target {
        Target {
            host: terminated(b"localhost"),
            port: 443,
            path: terminated(b"/"),
        }
    }
}

/// The target of `task`.
///
/// # Errors
///
/// [`ErrorCode::Refused`] when the URL is not exactly `https://`, the checked host, the checked
/// port and a path, or holds a byte outside printable ASCII. No checked task is refused.
pub(crate) fn target(task: &TaskSpec) -> Result<Target, ErrorCode> {
    let path = path_of(task).ok_or(ErrorCode::Refused)?;
    if !task.url.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ErrorCode::Refused);
    }
    // Port 0 has a meaning of its own to `WinHttpConnect`.
    let port = u16::try_from(task.port).ok().filter(|&port| port != 0);
    Ok(Target {
        host: terminated(task.host.as_bytes()),
        port: port.ok_or(ErrorCode::Refused)?,
        path: terminated(path.as_bytes()),
    })
}

/// What follows the host and the port in the URL of `task`; `None` when the URL names another
/// server.
fn path_of(task: &TaskSpec) -> Option<&str> {
    let after_host = task
        .url
        .strip_prefix(SCHEME)?
        .strip_prefix(task.host.as_str())?;
    let path = if task.port == HTTPS_PORT {
        after_host
    } else {
        let port = task.port.to_string();
        after_host.strip_prefix(':')?.strip_prefix(port.as_str())?
    };
    path.starts_with('/').then_some(path)
}

/// Whether `given`, the URL WinHTTP says the request is for, is the URL of `task`, byte for byte.
/// It may name the port 443, end in NULs, and leave the query out: Microsoft's page of
/// `WINHTTP_OPTION_URL` says that it can differ for "extra data, such as search strings". An
/// escape, another path or another server shows here, before anything is sent.
pub(crate) fn is_the_checked_url(task: &TaskSpec, given: &[u16]) -> bool {
    let end = given
        .iter()
        .rposition(|&unit| unit != 0)
        .map_or(0, |at| at + 1);
    let given = &given[..end];
    let Some(path) = path_of(task) else {
        return false;
    };
    let server = &task.url[..task.url.len() - path.len()];
    let without_query = path.split('?').next().unwrap_or(path);
    let named = if task.port == HTTPS_PORT { ":443" } else { "" };
    ["", named].iter().any(|port| {
        [path, without_query].iter().any(|path| {
            let parts = [server, port, path];
            let text = parts.iter().flat_map(|part| units(part.as_bytes()));
            given.iter().copied().eq(text)
        })
    })
}

/// What a write with no body says, so that a server does not wait for one or ask for its length.
/// WinHTTP may add it for some methods; the page of `WinHttpSendRequest` allows both to say it.
const NO_BODY: &[u8] = b"Content-Length: 0\r\n";

/// The headers of `task` as `WinHttpAddRequestHeaders` takes them, each line with its CR LF, and
/// [`NO_BODY`] for a write with none; empty for no header.
///
/// # Errors
///
/// [`ErrorCode::Refused`] for a byte that could end a line or start another: a value holds
/// printable ASCII and tab only, a name neither a blank nor a colon. No checked task is refused.
pub(crate) fn header_text(task: &TaskSpec) -> Result<WideText, ErrorCode> {
    let has_body = task
        .body
        .as_ref()
        .is_some_and(|body| !body.bytes().is_empty());
    let end = if has_body || is_get(task) {
        &[]
    } else {
        NO_BODY
    };
    let headers_len: usize = task
        .headers
        .iter()
        .map(|(name, value)| name.len() + value.len() + 4)
        .sum();
    let mut text = Zeroizing::new(Vec::with_capacity(headers_len + end.len()));
    for (name, value) in &task.headers {
        let is_name = !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && byte != b':');
        let is_value = value
            .iter()
            .all(|&byte| byte == b'\t' || (b' '..=b'~').contains(&byte));
        if !is_name || !is_value {
            return Err(ErrorCode::Refused);
        }
        for part in [name.as_bytes(), b": ", value.as_slice(), b"\r\n"] {
            text.extend(units(part));
        }
    }
    text.extend(units(end));
    Ok(text)
}

/// The method's name, NUL-terminated.
pub(crate) fn verb(method: &CStr) -> WideText {
    terminated(method.to_bytes())
}

/// ASCII `text` with a NUL after it.
fn terminated(text: &[u8]) -> WideText {
    let mut wide = Zeroizing::new(Vec::with_capacity(text.len() + 1));
    wide.extend(units(text));
    wide.push(0);
    wide
}

fn units(text: &[u8]) -> impl Iterator<Item = u16> + '_ {
    text.iter().copied().map(u16::from)
}
