//! The picture decoder of Framebind's Linux and Windows hosts, which have no system decoder they
//! can count on.
//!
//! [`RustDecoder`] is an [`ImageDecoder`](framebind_core::image::ImageDecoder) for PNG, JPEG, WebP
//! and the first frame of a GIF. Every file is treated as hostile: the numbers in it are checked
//! before memory is made from them, a decode is limited in memory and time, and a panic in a
//! decoding package refuses the picture.
//!
//! # What is promised
//!
//! Nothing: the crate is for `framebind-linux` and `framebind-windows` and may change in any
//! release. See the version promise in the docs of `framebind-core`.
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
