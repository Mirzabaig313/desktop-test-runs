//! Entry points of the `secure_store_reply` and `secure_store_request` fuzz targets in `fuzz/`.
//! Built only with `--cfg fuzzing`.

use zeroize::Zeroizing;

use crate::limits::{MAX_NAME_BYTES, MAX_SECRET_BYTES};
use crate::platform::request::Request;
use crate::platform::{CLEAR, DELETE, GET, PUT, SECURITY, UNLOCK, reply as half_reply};
use crate::wire::{Switches, reply, request};

/// Reads `bytes` as `[method, u8][reply]`. A reply that decodes has to be the one that a platform
/// half writes, byte for byte. `fuzz/seed-secure-store-vectors.sh` writes seeds in this layout.
pub fn secure_store_reply(bytes: &[u8]) {
    let Some((&method, message)) = bytes.split_first() else {
        return;
    };
    let written = match u32::from(method) {
        PUT | CLEAR | UNLOCK => reply::read_empty(message)
            .ok()
            .map(|()| half_reply::empty()),
        GET => reply::read_found(Zeroizing::new(message.to_vec()))
            .ok()
            .map(|secret| match secret {
                Some(secret) => {
                    assert!((1..=MAX_SECRET_BYTES).contains(&secret.expose().len()));
                    half_reply::found(&secret)
                }
                None => half_reply::none(),
            }),
        DELETE => reply::read_deleted(message).ok().map(half_reply::deleted),
        SECURITY => reply::read_security(message).ok().map(half_reply::security),
        _ => return,
    };
    if let Some(written) = written {
        assert_eq!(written.as_bytes(), message);
    }
}

/// Reads `bytes` as `[method, u8][request]`. A request that decodes has to be the one that the
/// app's side writes, byte for byte. One that passes the checks has a name and a secret within the
/// rules and no unknown switch. `fuzz/seed-secure-store-vectors.sh` writes seeds in this layout.
pub fn secure_store_request(bytes: &[u8]) {
    let Some((&method, message)) = bytes.split_first() else {
        return;
    };
    let read = Request::read(method.into(), Zeroizing::new(message.to_vec()));
    let Ok(read) = read else {
        return;
    };
    let is_checked = read.check().is_ok();
    let written = match &read {
        Request::Put {
            switches,
            name,
            secret,
        } => {
            if is_checked {
                assert_known(*switches);
                assert_name(name);
                assert!((1..=MAX_SECRET_BYTES).contains(&secret.expose().len()));
            }
            request::put(*switches, name, secret.expose())
        }
        Request::Get { switches, name } => {
            if is_checked {
                assert_known(*switches);
                assert_name(name);
            }
            request::get(*switches, name)
        }
        Request::Delete { name } => {
            if is_checked {
                assert_name(name);
            }
            request::delete(name)
        }
        Request::Clear => request::clear(),
        Request::Security { switches } => request::security(*switches),
        Request::Unlock { switches } => {
            if is_checked {
                assert_known(*switches);
            }
            request::unlock(*switches)
        }
    };
    assert_eq!(written.finish(), message);
}

fn assert_known(switches: Switches) {
    assert!(switches.0 <= 3);
}

/// Does not use the reader's own rule, so a fault in that rule shows.
fn assert_name(name: &str) {
    assert!(!name.is_empty() && name.len() <= MAX_NAME_BYTES);
    assert_ne!(name.as_bytes()[0], b'.');
    let allowed = b"abcdefghijklmnopqrstuvwxyz0123456789._-";
    assert!(name.bytes().all(|byte| allowed.contains(&byte)));
}
