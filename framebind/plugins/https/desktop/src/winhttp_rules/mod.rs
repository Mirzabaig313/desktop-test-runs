//! What the half decides about WinHTTP, with no call of it: the options of a session and a
//! request, the text it is given and gives back, the steps of a request, the waits between them
//! and the meaning of an error. Safe Rust, tested on every host; `winhttp` makes the calls.

pub(crate) mod closing;
pub(crate) mod codes;
pub(crate) mod head;
pub(crate) mod progress;
pub(crate) mod settings;
pub(crate) mod steps;
pub(crate) mod text;
pub(crate) mod write_sessions;
