//! The picture decoder of Framebind's Linux and Windows hosts, which have no decoder of the
//! system's that is always there.
//!
//! [`RustDecoder`] is an [`ImageDecoder`](framebind_core::image::ImageDecoder) for PNG, JPEG, WebP
//! and the first frame of a GIF. A picture comes from a stranger more often than not, and the app
//! that shows it may hold secrets, so a hostile file is the main case: every number in it is
//! checked before memory is made from it, a decode has a limit in memory and in time, and a panic
//! in a package ends as a refused picture.
//!
//! The formats are read by the packages `png`, `zune-jpeg`, `image-webp` and `gif`, none of which
//! has `unsafe` code of its own as they are built here. The crate itself reads the containers, the
//! colour profiles photos carry (three primaries and three curves, or one grey curve) and the EXIF
//! orientation, and scales the rows.
//!
//! # What is promised
//!
//! Nothing here is: the crate is for `framebind-linux` and `framebind-windows`, outside the version
//! promise that `framebind-core`'s crate doc states, and may change in any release.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod budget;
mod canvas;
mod color;
mod decoder;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
mod gif;
mod jpeg;
mod orientation;
mod pieces;
mod png;
#[cfg(test)]
mod tests;
mod webp;

pub use decoder::RustDecoder;
