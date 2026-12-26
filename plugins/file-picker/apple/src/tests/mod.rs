//! The half with a fake picker, under the driver that runs a half as a host does; and the kinds
//! of the types, the half's constants and the crate's no-logging scan.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{PluginError, Reader, Writer};
use framebind_plugin_file_picker::platform::ErrorCode;

pub(crate) mod fake;
mod half;
mod logging;
mod outcome;
mod pick;
mod presenter;
mod types;

/// A hang guard only: every wait ends by the event it waits for.
pub(crate) const LONG: Duration = Duration::from_secs(10);

/// A picker's reply, read field by field.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) name: String,
    pub(crate) mime_type: String,
    pub(crate) bytes: Vec<u8>,
}

/// A request for `types`.
pub(crate) fn request(types: &[&str]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1);
    w.u32(u32::try_from(types.len()).expect("a few types"));
    for mime_type in types {
        w.str(mime_type);
    }
    w.finish()
}

/// The file of a reply; `None` for a closed picker.
pub(crate) fn file_of(reply: &[u8]) -> Option<Reply> {
    let mut r = Reader::new(reply);
    assert_eq!(r.u8().ok(), Some(1), "the wire's version");
    if r.u8().expect("the result") == 0 {
        r.finish().expect("nothing after a closed picker");
        return None;
    }
    let name = r.str().expect("the name").to_owned();
    let mime_type = r.str().expect("the type").to_owned();
    let size = r.u32().expect("the size");
    let bytes = r.bytes().expect("the bytes").to_vec();
    r.finish().expect("nothing after the bytes");
    assert_eq!(usize::try_from(size), Ok(bytes.len()));
    Some(Reply {
        name,
        mime_type,
        bytes,
    })
}

/// The answer that carries `code`.
pub(crate) fn coded(code: ErrorCode) -> Result<Vec<u8>, PluginError> {
    Err(code.into())
}

/// Locks a test's mutex; a panic of another test thread does not hide this one's result.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
