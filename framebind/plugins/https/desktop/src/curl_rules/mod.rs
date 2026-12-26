//! What the half decides about libcurl, with no call of it: the steps of the load, the options of
//! a request and the meaning of an error code. Safe Rust, tested on every host.

pub(crate) mod codes;
pub(crate) mod load;
pub(crate) mod settings;
