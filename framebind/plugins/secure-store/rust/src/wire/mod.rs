//! The messages between this crate and a platform half, in the layouts of
//! `plugins/secure-store/wire-vectors.txt`: the numbers, the version and the switches here, the
//! error codes in `codes`, the requests this crate writes in `request` and the replies it reads in
//! `reply`. The other two directions are in `platform`.

use framebind_core::plugin::{DecodeError, Reader, Writer};

use crate::strength::Strength;

mod codes;
pub(crate) mod reply;
pub(crate) mod request;

pub use codes::ErrorCode;

/// The method of a put.
pub const PUT: u32 = 1;
/// The method of a get.
pub const GET: u32 = 2;
/// The method of a delete.
pub const DELETE: u32 = 3;
/// The method that deletes every secret of the app.
pub const CLEAR: u32 = 4;
/// The method that asks how the store protects.
pub const SECURITY: u32 = 5;
/// The method that opens a locked store, and may ask the user.
pub const UNLOCK: u32 = 6;

/// The byte that starts every message, in both directions. The two halves are published apart, so a
/// changed layout or a new value of an enum takes the next number, and a reader refuses a number it
/// does not know.
pub(crate) const VERSION: u8 = 1;

/// The byte of a get's reply when no secret has the name.
pub(crate) const NONE: u8 = 0;
/// The byte of a get's reply in front of the secret.
pub(crate) const FOUND: u8 = 1;

/// What a store asks for, as one byte. It can hold a switch that this version does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Switches(pub(crate) u8);

impl Switches {
    const APP_ONLY: u8 = 0b01;
    const IN_HARDWARE: u8 = 0b10;

    pub(crate) const fn of(strength: Strength) -> Switches {
        let app_only = if strength.needs_app_only() {
            Switches::APP_ONLY
        } else {
            0
        };
        let in_hardware = if strength.needs_hardware() {
            Switches::IN_HARDWARE
        } else {
            0
        };
        Switches(app_only | in_hardware)
    }

    pub(crate) const fn has_unknown(self) -> bool {
        self.0 & !(Switches::APP_ONLY | Switches::IN_HARDWARE) != 0
    }

    /// What the switches that this version knows ask for.
    pub(crate) const fn known(self) -> Strength {
        let strength = if self.0 & Switches::APP_ONLY == 0 {
            Strength::any_strength()
        } else {
            Strength::app_only()
        };
        if self.0 & Switches::IN_HARDWARE == 0 {
            strength
        } else {
            strength.in_hardware()
        }
    }
}

/// A message that is not in the layout. It says no more, and nothing of the message.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Malformed;

impl From<DecodeError> for Malformed {
    fn from(_: DecodeError) -> Malformed {
        Malformed
    }
}

/// Reads a whole message: the version, then `fields`, then nothing more.
pub(crate) fn read_message<'m, T>(
    message: &'m [u8],
    fields: impl FnOnce(&mut Reader<'m>) -> Result<T, Malformed>,
) -> Result<T, Malformed> {
    let mut reader = Reader::new(message);
    if reader.u8()? != VERSION {
        return Err(Malformed);
    }
    let read = fields(&mut reader)?;
    reader.finish()?;
    Ok(read)
}

/// A message with its version, for the fields behind it. It wipes every buffer it lets go of.
pub(crate) fn start_message() -> Writer {
    let mut message = Writer::sensitive();
    message.u8(VERSION);
    message
}
