//! The replies, as the app's side reads them. Anything outside the layout is refused whole and
//! wiped, and is never read as "no secret".

use zeroize::Zeroizing;

use super::{FOUND, Malformed, NONE, read_message};
use crate::rules::check_secret_size;
use crate::secret::Secret;
use crate::security::{KeyHolder, Readers, StoreSecurity};

/// Of a put, a `clear` and an `unlock`.
pub(crate) fn read_empty(reply: &[u8]) -> Result<(), Malformed> {
    read_message(reply, |_| Ok(()))
}

/// The secret stays in the reply's own buffer.
pub(crate) fn read_found(reply: Zeroizing<Vec<u8>>) -> Result<Option<Secret>, Malformed> {
    let len = read_message(&reply, |fields| match fields.u8()? {
        NONE => Ok(None),
        FOUND => {
            let len = fields.bytes()?.len();
            check_secret_size(len).map_err(|_| Malformed)?;
            Ok(Some(len))
        }
        _ => Err(Malformed),
    })?;
    Ok(len.map(|len| Secret::from_end_of(reply, len)))
}

pub(crate) fn read_deleted(reply: &[u8]) -> Result<bool, Malformed> {
    read_message(reply, |fields| Ok(fields.bool()?))
}

pub(crate) fn read_security(reply: &[u8]) -> Result<StoreSecurity, Malformed> {
    read_message(reply, |fields| {
        let readers = Readers::from_number(fields.u8()?).ok_or(Malformed)?;
        let key = KeyHolder::from_number(fields.u8()?).ok_or(Malformed)?;
        Ok(StoreSecurity::new(readers, key))
    })
}
