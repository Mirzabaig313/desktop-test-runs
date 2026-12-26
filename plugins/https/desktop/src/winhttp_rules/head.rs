//! The response's head as WinHTTP gives it, one text of every header line, handed on to the
//! [`Exchange`]; and the body length it promises, which WinHTTP does not hold the server to.

use framebind_plugin_https::platform::ErrorCode;
use zeroize::Zeroizing;

use crate::engine::{Exchange, Flow};

/// The body's length: what the head promises, and what came so far.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BodyLength {
    promised: Option<u64>,
    read: u64,
}

impl BodyLength {
    /// Counts a chunk of `len` bytes.
    pub(crate) fn add(&mut self, len: usize) {
        self.read = self.read.saturating_add(len as u64);
    }

    /// The body ended.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Io`] for a body shorter than promised. Microsoft's `WinHttpReadData` page calls
    /// a read of 0 bytes the end of a response and does not say that a cut one is an error. With no
    /// length to compare, WinHTTP's own word is all there is.
    pub(crate) fn finish(&self) -> Result<(), ErrorCode> {
        match self.promised {
            Some(promised) if self.read < promised => Err(ErrorCode::Io),
            _ => Ok(()),
        }
    }
}

/// Reads `text` (`WINHTTP_QUERY_RAW_HEADERS_CRLF`: the status line and every header line, each
/// with its CR LF) into `exchange`, up to its first blank line. `is_decoded` says whether WinHTTP
/// undoes the body's encoding. The caller knows that the server sent it, and not a proxy.
///
/// # Errors
///
/// [`ErrorCode::Io`] for a text that is not UTF-16 or is empty, and when `exchange` gives the
/// request up, which it does too at a body with no status line before it.
pub(crate) fn read_head(
    text: &[u16],
    is_decoded: bool,
    exchange: &mut Exchange<'_>,
) -> Result<BodyLength, ErrorCode> {
    let text = utf8_of(text)?;
    let mut lines = text
        .split_inclusive('\n')
        .take_while(|line| !is_blank(line));
    let first = lines.next().ok_or(ErrorCode::Io)?;
    let status = first.split_ascii_whitespace().nth(1).unwrap_or("");
    let has_body = !matches!(status, "204" | "304");
    hand_on(exchange, first)?;
    let mut promise = Promise::default();
    for line in lines {
        promise.read(line);
        hand_on(exchange, line)?;
    }
    hand_on(exchange, "\r\n")?;
    Ok(BodyLength {
        promised: promise.length(is_decoded).filter(|_| has_body),
        read: 0,
    })
}

fn is_blank(line: &str) -> bool {
    line.trim_end_matches(['\r', '\n']).is_empty()
}

fn hand_on(exchange: &mut Exchange<'_>, line: &str) -> Result<(), ErrorCode> {
    match exchange.header(line.as_bytes()) {
        Flow::Continue => Ok(()),
        Flow::Abort => Err(ErrorCode::Io),
    }
}

/// The content codings WinHTTP undoes; it hands every other on as it came.
const UNDONE: [&str; 3] = ["gzip", "x-gzip", "deflate"];

/// The header lines that say how long the body is.
#[derive(Default)]
struct Promise {
    length: Option<u64>,
    is_chunked: bool,
    /// Whether the body has a coding of [`UNDONE`].
    is_undone: bool,
}

impl Promise {
    fn read(&mut self, line: &str) {
        let Some((name, value)) = line.split_once(':') else {
            return;
        };
        if name.eq_ignore_ascii_case("Content-Length") {
            self.length = value.trim().parse().ok();
        } else if name.eq_ignore_ascii_case("Transfer-Encoding") {
            self.is_chunked = true;
        } else if name.eq_ignore_ascii_case("Content-Encoding") {
            let is_undone = |coding: &str| {
                UNDONE
                    .iter()
                    .any(|undone| undone.eq_ignore_ascii_case(coding))
            };
            self.is_undone = value.split(',').map(str::trim).any(is_undone);
        }
    }

    /// The bytes the half gets at least. A length beside a transfer encoding means nothing, and
    /// one beside an encoding that WinHTTP undoes counts the bytes before it did.
    fn length(&self, is_decoded: bool) -> Option<u64> {
        let counts_other_bytes = self.is_chunked || (is_decoded && self.is_undone);
        self.length.filter(|_| !counts_other_bytes)
    }
}

/// `text` in UTF-8, wiped when it drops, in a buffer with room for the longest form of it.
fn utf8_of(text: &[u16]) -> Result<Zeroizing<String>, ErrorCode> {
    let mut utf8 = Zeroizing::new(String::with_capacity(text.len().saturating_mul(3)));
    for unit in char::decode_utf16(text.iter().copied()) {
        utf8.push(unit.map_err(|_| ErrorCode::Io)?);
    }
    Ok(utf8)
}
