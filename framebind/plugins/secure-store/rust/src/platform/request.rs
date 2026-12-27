//! The requests, as a platform half reads them: strictly, as hostile input. Reading is the first
//! check and says only whether the message is in the layout; [`Request::check`] makes those that
//! need no keeper.

use framebind_core::plugin::PluginError;
use zeroize::Zeroizing;

use super::{CLEAR, DELETE, ErrorCode, GET, PUT, SECURITY, UNLOCK};
use crate::rules::{check_name, check_secret_size};
use crate::secret::Secret;
use crate::wire::{Malformed, Switches, read_message};

/// A name out of a request, wiped when it drops: an app can make one of something about its user.
pub(crate) type Name = Zeroizing<String>;

/// A request that was in the layout. What it holds is not checked.
pub(crate) enum Request {
    Put {
        switches: Switches,
        name: Name,
        secret: Secret,
    },
    Get {
        switches: Switches,
        name: Name,
    },
    Delete {
        name: Name,
    },
    Clear,
    Security {
        switches: Switches,
    },
    Unlock {
        switches: Switches,
    },
}

impl Request {
    /// Reads the payload of a call of `method`. A put's secret stays in the payload's own buffer;
    /// the buffer of any other request is wiped here, and so is one that is refused.
    ///
    /// # Errors
    ///
    /// `UnknownMethod`, and `BadMessage` for a payload that is not in the method's layout.
    pub(crate) fn read(method: u32, payload: Zeroizing<Vec<u8>>) -> Result<Request, PluginError> {
        let read = match method {
            PUT => return read_put(payload).map_err(bad_message),
            GET => read_message(&payload, |fields| {
                Ok(Request::Get {
                    switches: Switches(fields.u8()?),
                    name: owned(fields.str()?),
                })
            }),
            DELETE => read_message(&payload, |fields| {
                let name = owned(fields.str()?);
                Ok(Request::Delete { name })
            }),
            CLEAR => read_message(&payload, |_| Ok(Request::Clear)),
            SECURITY => read_message(&payload, |fields| {
                let switches = Switches(fields.u8()?);
                Ok(Request::Security { switches })
            }),
            UNLOCK => read_message(&payload, |fields| {
                let switches = Switches(fields.u8()?);
                Ok(Request::Unlock { switches })
            }),
            _ => return Err(PluginError::UnknownMethod),
        };
        read.map_err(bad_message)
    }

    /// The switches, the name and the secret's size, in this order.
    pub(crate) fn check(&self) -> Result<(), ErrorCode> {
        match self {
            Request::Put {
                switches,
                name,
                secret,
            } => {
                check_known(*switches)?;
                check_name(name)?;
                check_secret_size(secret.expose().len())
            }
            Request::Get { switches, name } => {
                check_known(*switches)?;
                check_name(name)
            }
            Request::Delete { name } => check_name(name),
            Request::Unlock { switches } => check_known(*switches),
            // `security` promises nothing, so it answers for the switches it knows.
            Request::Clear | Request::Security { .. } => Ok(()),
        }
    }
}

fn read_put(payload: Zeroizing<Vec<u8>>) -> Result<Request, Malformed> {
    let (switches, name, secret_len) = read_message(&payload, |fields| {
        let switches = Switches(fields.u8()?);
        let name = owned(fields.str()?);
        Ok((switches, name, fields.bytes()?.len()))
    })?;
    Ok(Request::Put {
        switches,
        name,
        secret: Secret::from_end_of(payload, secret_len),
    })
}

fn owned(name: &str) -> Name {
    Zeroizing::new(name.to_owned())
}

/// A switch of a newer version asks for something this half cannot promise.
fn check_known(switches: Switches) -> Result<(), ErrorCode> {
    if switches.has_unknown() {
        Err(ErrorCode::TooWeak)
    } else {
        Ok(())
    }
}

fn bad_message(_: Malformed) -> PluginError {
    PluginError::BadMessage
}
