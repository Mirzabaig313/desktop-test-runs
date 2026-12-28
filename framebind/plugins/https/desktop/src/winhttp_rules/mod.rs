//! What the half decides about WinHTTP, with no call of it, so that the tests run on every host.
//! `winhttp` makes the calls.

pub(crate) mod closing;
pub(crate) mod codes;
pub(crate) mod head;
pub(crate) mod progress;
pub(crate) mod settings;
pub(crate) mod steps;
pub(crate) mod text;
pub(crate) mod write_sessions;
