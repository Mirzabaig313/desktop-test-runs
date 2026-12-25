//! Everything libcurl is told for one request, as data: the options in the order they are set,
//! and the header lines. Every option is set again for every request, a security option even
//! where libcurl's default is the same value.

use std::ffi::{CStr, c_int};

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};
use zeroize::Zeroizing;

use super::codes::{OK, code_of};

/// The options' numbers, each `CURLOPTTYPE_*` base plus the number in `curl/curl.h` (8.14.1; the
/// line of each is beside it).
pub(crate) mod option {
    use std::ffi::c_int;

    /// Line 1146.
    pub(crate) const WRITEDATA: c_int = 10_001;
    /// Line 1149.
    pub(crate) const URL: c_int = 10_002;
    /// Line 1177.
    pub(crate) const WRITEFUNCTION: c_int = 20_011;
    /// Line 1198.
    pub(crate) const POSTFIELDS: c_int = 10_015;
    /// Line 1235.
    pub(crate) const HTTPHEADER: c_int = 10_023;
    /// Line 1255.
    pub(crate) const HEADERDATA: c_int = 10_029;
    /// Line 1263.
    pub(crate) const SSLVERSION: c_int = 32;
    /// Line 1278.
    pub(crate) const CUSTOMREQUEST: c_int = 10_036;
    /// Line 1291.
    pub(crate) const VERBOSE: c_int = 41;
    /// Line 1297.
    pub(crate) const NOPROGRESS: c_int = 43;
    /// Line 1319.
    pub(crate) const NETRC: c_int = 51;
    /// Line 1322.
    pub(crate) const FOLLOWLOCATION: c_int = 52;
    /// Line 1342.
    pub(crate) const XFERINFODATA: c_int = 10_057;
    /// Line 1367.
    pub(crate) const SSL_VERIFYPEER: c_int = 64;
    /// Line 1395.
    pub(crate) const FRESH_CONNECT: c_int = 74;
    /// Line 1400.
    pub(crate) const FORBID_REUSE: c_int = 75;
    /// Line 1417.
    pub(crate) const HEADERFUNCTION: c_int = 20_079;
    /// Line 1422.
    pub(crate) const HTTPGET: c_int = 80;
    /// Line 1427.
    pub(crate) const SSL_VERIFYHOST: c_int = 81;
    /// Line 1438.
    pub(crate) const HTTP_VERSION: c_int = 84;
    /// Line 1484.
    pub(crate) const CAPATH: c_int = 10_097;
    /// Line 1492.
    pub(crate) const NOSIGNAL: c_int = 99;
    /// Line 1505.
    pub(crate) const ACCEPT_ENCODING: c_int = 10_102;
    /// Line 1595.
    pub(crate) const POSTFIELDSIZE_LARGE: c_int = 30_120;
    /// Line 1706.
    pub(crate) const TIMEOUT_MS: c_int = 155;
    /// Line 1707.
    pub(crate) const CONNECTTIMEOUT_MS: c_int = 156;
    /// Line 1789.
    pub(crate) const PROTOCOLS: c_int = 181;
    /// Line 1795.
    pub(crate) const REDIR_PROTOCOLS: c_int = 182;
    /// Line 1920.
    pub(crate) const XFERINFOFUNCTION: c_int = 20_219;
    /// Line 1957.
    pub(crate) const HEADEROPT: c_int = 229;
    /// Line 1973.
    pub(crate) const PATH_AS_IS: c_int = 234;
    /// Line 2020.
    pub(crate) const PROXY_SSL_VERIFYPEER: c_int = 248;
    /// Line 2025.
    pub(crate) const PROXY_SSL_VERIFYHOST: c_int = 249;
    /// Line 2029.
    pub(crate) const PROXY_SSLVERSION: c_int = 250;
    /// Line 2078.
    pub(crate) const SUPPRESS_CONNECT_HEADERS: c_int = 265;
    /// Line 2137.
    pub(crate) const HTTP09_ALLOWED: c_int = 285;
    /// Line 2199.
    pub(crate) const CAINFO_BLOB: c_int = 40_309;
    /// Line 2245.
    pub(crate) const QUICK_EXIT: c_int = 322;
    /// Line 2233.
    pub(crate) const PROTOCOLS_STR: c_int = 10_318;
    /// Line 2236.
    pub(crate) const REDIR_PROTOCOLS_STR: c_int = 10_319;
}

/// 7.85.0, the first with `CURLOPT_PROTOCOLS_STR` and `CURLOPT_REDIR_PROTOCOLS_STR`.
const PROTOCOLS_STR_SINCE: u32 = 0x07_55_00;
/// 7.64.0, the first with `CURLOPT_HTTP09_ALLOWED`.
const HTTP09_ALLOWED_SINCE: u32 = 0x07_40_00;

/// 8.20.0, whose handles own the threads of their name lookups. There `CURLOPT_QUICK_EXIT` decides
/// one thing: whether the cleanup of a handle waits for them.
const HANDLES_OWN_LOOKUPS_SINCE: u32 = 0x08_14_00;

/// `CURL_HTTP_VERSION_1_1` (`curl/curl.h:2317`).
const HTTP_1_1: i32 = 2;
/// `CURLPROTO_HTTPS` (`curl/curl.h:1080`).
const PROTOCOL_HTTPS: i32 = 1 << 1;
/// `CURL_SSLVERSION_TLSv1_2` (`curl/curl.h:2375`): TLS 1.2 or later.
const TLS_1_2: i32 = 6;
/// `CURL_NETRC_IGNORED` (`curl/curl.h:2356`).
const NETRC_IGNORED: i32 = 0;
/// `CURLHEADER_SEPARATE` (`curl/curl.h:1032`).
const HEADERS_TO_THE_SERVER_ONLY: i32 = 1 << 0;
/// `CURLOPT_SSL_VERIFYHOST`'s value that checks the certificate's name.
const VERIFY_NAME: i32 = 2;

/// The half's function libcurl calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Callback {
    Write,
    Header,
    Progress,
}

/// One option and its value, in the type its page documents.
pub(crate) enum Setting<'a> {
    /// A `long`.
    Long(c_int, i32),
    /// A `curl_off_t`.
    Size(c_int, i64),
    /// A string, which libcurl copies.
    Text(c_int, &'a CStr),
    /// The request's body, which libcurl reads in place.
    Body(c_int, &'a [u8]),
    /// A null pointer.
    Clear(c_int),
    /// A certificate in PEM, which libcurl copies.
    Certificate(c_int, &'a [u8]),
    /// One of the half's functions.
    Callback(c_int, Callback),
    /// The pointer the half's functions get.
    Context(c_int),
    /// The list of [`header_lines`].
    HeaderList(c_int),
}

/// A NUL-terminated string that may hold a secret, wiped when it drops.
pub(crate) struct SecretText(Zeroizing<Vec<u8>>);

impl SecretText {
    /// The text of `parts`, one after the other, in one buffer of its exact length, so no partial
    /// copy is freed unwiped; `None` when a part holds a NUL.
    fn of(parts: &[&[u8]]) -> Option<SecretText> {
        let len: usize = parts.iter().map(|part| part.len()).sum();
        let mut text = Zeroizing::new(Vec::with_capacity(len + 1));
        parts.iter().for_each(|part| text.extend_from_slice(part));
        text.push(0);
        CStr::from_bytes_with_nul(&text)
            .is_ok()
            .then_some(SecretText(text))
    }

    pub(crate) fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.0).expect("checked in `of`")
    }
}

/// The URL as libcurl takes it. Every caller's task passed the check, which allows no NUL.
///
/// # Errors
///
/// [`ErrorCode::Refused`] for a NUL.
pub(crate) fn url_text(task: &TaskSpec) -> Result<SecretText, ErrorCode> {
    SecretText::of(&[task.url.as_bytes()]).ok_or(ErrorCode::Refused)
}

/// The options of `task`, whose URL is `url`, on a libcurl of `version` (as `curl_version_info`
/// numbers it); with `only_root`, one certificate in PEM, as the only trusted root.
pub(crate) fn settings<'a>(
    task: &'a TaskSpec,
    url: &'a CStr,
    version: u32,
    only_root: Option<&'a [u8]>,
) -> Vec<Setting<'a>> {
    let mut table = vec![Setting::Long(option::VERBOSE, 0)];
    allow_https_only(&mut table, version);
    keep_proxy_headers_apart(&mut table, version);
    check_servers(&mut table, only_root);
    table.extend([
        Setting::Long(option::NETRC, NETRC_IGNORED),
        Setting::Long(option::HEADEROPT, HEADERS_TO_THE_SERVER_ONLY),
        // No segment is taken out of the path. libcurl drops a `?` with nothing after it all the
        // same.
        Setting::Long(option::PATH_AS_IS, 1),
        Setting::Long(option::NOSIGNAL, 1),
        Setting::Text(option::URL, url),
        Setting::Long(option::CONNECTTIMEOUT_MS, long(task.connect_timeout_ms)),
        Setting::Long(option::TIMEOUT_MS, long(task.deadline_ms)),
        Setting::Callback(option::WRITEFUNCTION, Callback::Write),
        Setting::Context(option::WRITEDATA),
        Setting::Callback(option::HEADERFUNCTION, Callback::Header),
        Setting::Context(option::HEADERDATA),
        Setting::Callback(option::XFERINFOFUNCTION, Callback::Progress),
        Setting::Context(option::XFERINFODATA),
        Setting::Long(option::NOPROGRESS, 0),
        Setting::HeaderList(option::HTTPHEADER),
    ]);
    if version >= HANDLES_OWN_LOOKUPS_SINCE {
        table.push(Setting::Long(option::QUICK_EXIT, 1));
    }
    if !names(task, "Accept-Encoding") {
        // Every encoding the library undoes itself.
        table.push(Setting::Text(option::ACCEPT_ENCODING, c""));
    }
    choose_method(&mut table, task);
    table
}

/// HTTPS for the request, and for a redirect, which is not followed in the first place.
fn allow_https_only(table: &mut Vec<Setting<'_>>, version: u32) {
    table.extend(if version >= PROTOCOLS_STR_SINCE {
        [
            Setting::Text(option::PROTOCOLS_STR, c"https"),
            Setting::Text(option::REDIR_PROTOCOLS_STR, c"https"),
        ]
    } else {
        [
            Setting::Long(option::PROTOCOLS, PROTOCOL_HTTPS),
            Setting::Long(option::REDIR_PROTOCOLS, PROTOCOL_HTTPS),
        ]
    });
    table.push(Setting::Long(option::FOLLOWLOCATION, 0));
}

/// A proxy's headers never read as the server's: they come to the half, which counts them and
/// starts over at the server's status line. With HTTP/0.9 a server answers with no status line, so
/// where that cannot be turned off, libcurl keeps the proxy's headers to itself.
fn keep_proxy_headers_apart(table: &mut Vec<Setting<'_>>, version: u32) {
    if version >= HTTP09_ALLOWED_SINCE {
        table.push(Setting::Long(option::HTTP09_ALLOWED, 0));
        table.push(Setting::Long(option::SUPPRESS_CONNECT_HEADERS, 0));
    } else {
        table.push(Setting::Long(option::SUPPRESS_CONNECT_HEADERS, 1));
    }
}

/// The certificate and its name checked, for the server and for a proxy reached over TLS.
fn check_servers<'a>(table: &mut Vec<Setting<'a>>, only_root: Option<&'a [u8]>) {
    table.extend([
        Setting::Long(option::SSL_VERIFYPEER, 1),
        Setting::Long(option::SSL_VERIFYHOST, VERIFY_NAME),
        Setting::Long(option::SSLVERSION, TLS_1_2),
        Setting::Long(option::PROXY_SSL_VERIFYPEER, 1),
        Setting::Long(option::PROXY_SSL_VERIFYHOST, VERIFY_NAME),
        Setting::Long(option::PROXY_SSLVERSION, TLS_1_2),
    ]);
    if let Some(pem) = only_root {
        // libcurl reads its default folder of roots beside a certificate from memory.
        table.push(Setting::Clear(option::CAPATH));
        table.push(Setting::Certificate(option::CAINFO_BLOB, pem));
    }
}

fn choose_method<'a>(table: &mut Vec<Setting<'a>>, task: &'a TaskSpec) {
    if task.method == c"GET" {
        table.push(Setting::Long(option::HTTPGET, 1));
        return;
    }
    let body = task.body.as_ref().map_or(&[][..], |body| body.bytes());
    // libcurl sends a request again, its body included, when a kept connection dies before the
    // answer and when an HTTP/2 server refuses the stream or asks for HTTP/1.1. So a request that
    // changes something gets a new connection over HTTP/1.1. It is closed after, or each such
    // request would leave one more connection open.
    table.push(Setting::Long(option::HTTP_VERSION, HTTP_1_1));
    table.push(Setting::Long(option::FRESH_CONNECT, 1));
    table.push(Setting::Long(option::FORBID_REUSE, 1));
    let len = i64::try_from(body.len()).unwrap_or(i64::MAX);
    table.push(Setting::Size(option::POSTFIELDSIZE_LARGE, len));
    table.push(Setting::Body(option::POSTFIELDS, body));
    if task.method != c"POST" {
        table.push(Setting::Text(option::CUSTOMREQUEST, task.method));
    }
}

/// A checked bound, at most `MAX_DEADLINE_MS`, which the type holds.
fn long(ms: u32) -> i32 {
    i32::try_from(ms).unwrap_or(i32::MAX)
}

/// Whether `task` names the header `name`.
fn names(task: &TaskSpec, name: &str) -> bool {
    task.headers
        .iter()
        .any(|(named, _)| named.eq_ignore_ascii_case(name))
}

/// The lines of `CURLOPT_HTTPHEADER`: the request's headers, then `Name:` for each header libcurl
/// adds by itself and the request does not name, which takes it away. No request names `Expect`
/// (the plugin's check refuses it), so libcurl never waits for a 100 and never sends a request
/// again after a 417.
///
/// # Errors
///
/// [`ErrorCode::Refused`] for a NUL, which the check allows in no header.
pub(crate) fn header_lines(task: &TaskSpec) -> Result<Vec<SecretText>, ErrorCode> {
    let own = task.headers.iter().map(|(name, value)| {
        if value.iter().all(|byte| matches!(byte, b' ' | b'\t')) {
            // `Name:` would take the header away; `Name;` sends it with no value.
            SecretText::of(&[name.as_bytes(), b";"])
        } else {
            SecretText::of(&[name.as_bytes(), b": ", value])
        }
    });
    let removed = ["Expect", "Accept", "Content-Type"]
        .into_iter()
        .filter(|name| !names(task, name))
        .map(|name| SecretText::of(&[name.as_bytes(), b":"]));
    own.chain(removed)
        .collect::<Option<Vec<_>>>()
        .ok_or(ErrorCode::Refused)
}

/// Sets each of `table` with `set`, then runs `perform`; both answer a `CURLcode`.
///
/// # Errors
///
/// [`ErrorCode::Io`] at the first setting that is refused, with nothing sent, and the code of a
/// transfer that failed.
pub(crate) fn send(
    table: &[Setting<'_>],
    mut set: impl FnMut(&Setting<'_>) -> c_int,
    perform: impl FnOnce() -> c_int,
) -> Result<(), ErrorCode> {
    if table.iter().any(|setting| set(setting) != OK) {
        return Err(ErrorCode::Io);
    }
    match perform() {
        OK => Ok(()),
        code => Err(code_of(code)),
    }
}
