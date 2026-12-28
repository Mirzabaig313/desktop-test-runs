//! The steps that load and initialise the system's libcurl.

use std::ffi::CStr;

/// Tried in this order: the usual name, then Debian's build on GnuTLS.
pub(crate) const LIBRARIES: [&CStr; 2] = [c"libcurl.so.4", c"libcurl-gnutls.so.4"];

/// 7.54.0, as `curl_version_info` numbers it: the first with `CURLOPT_SUPPRESS_CONNECT_HEADERS`,
/// the newest option every request needs.
pub(crate) const MIN_VERSION: u32 = 0x07_36_00;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Version {
    /// `version_num`: a byte each for the major, the minor and the patch number.
    pub(crate) number: u32,
    /// Whether `curl_global_init` may run beside other threads (`CURL_VERSION_THREADSAFE`).
    pub(crate) is_thread_safe: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unavailable {
    /// The process is told to write its TLS keys to a file.
    KeyLog,
    /// None is installed, or none that the half can use.
    Missing,
}

pub(crate) trait Loader {
    type Library;

    fn key_log_is_set(&self) -> bool;

    /// `None` when the library `name` is missing or lacks a function the half calls.
    fn open(&self, name: &'static CStr) -> Option<Self::Library>;

    /// Called once for each library opened, before `init`.
    fn version(&self, library: &Self::Library) -> Version;

    /// How many threads the process has. `None` when that cannot be read.
    fn threads(&self) -> Option<usize>;

    fn init(&self, library: &Self::Library) -> bool;
}

/// Loads and initialises libcurl. Returns the library and its version's number.
///
/// `SSLKEYLOGFILE` is checked before anything is loaded, as libcurl's OpenSSL build opens the file
/// in its global init and keeps it open.
pub(crate) fn load<L: Loader>(machine: &L) -> Result<(L::Library, u32), Unavailable> {
    if machine.key_log_is_set() {
        return Err(Unavailable::KeyLog);
    }
    let (library, version) = LIBRARIES
        .into_iter()
        .filter_map(|name| machine.open(name))
        .map(|library| {
            let version = machine.version(&library);
            (library, version)
        })
        .find(|(_, version)| version.number >= MIN_VERSION)
        .ok_or(Unavailable::Missing)?;
    if !version.is_thread_safe && machine.threads() != Some(1) {
        return Err(Unavailable::Missing);
    }
    if !machine.init(&library) {
        return Err(Unavailable::Missing);
    }
    Ok((library, version.number))
}
