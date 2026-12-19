//! The messages between this crate and the platform half, in the layouts of
//! `plugins/connectivity/wire-vectors.txt`.

use framebind_core::plugin::{DecodeError, PluginError, Reader};

use crate::{Connectivity, NetworkKind};

/// The method that asks for the current state; no payload.
pub(crate) const STATE: u32 = 1;
/// The event the platform half sends when the default network changes.
pub(crate) const CHANGED: u32 = 1;

/// Reads the reply of [`STATE`] and the payload of [`CHANGED`]: `bool online`, `bool metered`,
/// `u8 kind`, nothing after. Any other length, a flag byte other than 0 or 1, or a kind past 4 is
/// [`PluginError::BadMessage`].
pub(crate) fn read_state(bytes: &[u8]) -> Result<Connectivity, PluginError> {
    let mut r = Reader::new(bytes);
    let online = r.bool().map_err(bad)?;
    let metered = r.bool().map_err(bad)?;
    let kind = match r.u8().map_err(bad)? {
        0 => NetworkKind::None,
        1 => NetworkKind::Wifi,
        2 => NetworkKind::Cellular,
        3 => NetworkKind::Wired,
        4 => NetworkKind::Other,
        _ => return Err(PluginError::BadMessage),
    };
    r.finish().map_err(bad)?;
    Ok(Connectivity::new(online, metered, kind))
}

fn bad(_: DecodeError) -> PluginError {
    PluginError::BadMessage
}
