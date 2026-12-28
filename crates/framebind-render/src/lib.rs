//! The renderer of Framebind: the [`Scene`](scene::Scene) display list, the GPU instance types, the
//! [`Backend`](backend::Backend) trait, and its Vulkan, Metal and Direct3D 11 implementations.
//!
//! A scene is in physical pixels, origin at the top left. Colours are straight sRGB
//! [`Rgba`](color::Rgba), converted to linear premultiplied when instances are built.
//!
//! # What is promised
//!
//! An app uses this crate through `framebind-core`, which re-exports what an app needs:
//! [`Rgba`](color::Rgba), [`ClassCost`](cost::ClassCost), [`FrameCost`](cost::FrameCost),
//! [`GlassCost`](cost::GlassCost), [`FrameReport`](report::FrameReport),
//! [`RendererConfig`](renderer_config::RendererConfig),
//! [`RendererStage`](renderer_config::RendererStage), [`StageChoice`](renderer_config::StageChoice)
//! and [`BackendPreference`](renderer_config::BackendPreference). Those follow the version promise
//! in `framebind-core`'s crate doc. Everything else is for Framebind's own crates and may change in
//! any release.

#![warn(missing_docs)]
// On Android `thread_local!` expands to the OS-key implementation, which the lint misreads even
// when the initialiser is already `const { .. }`.
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]
pub mod backend;
mod clip;
/// Colours: [`Rgba`](color::Rgba) and its conversion for the GPU.
pub mod color;
/// The cost model: how many pixels each shader class shades in a frame.
pub mod cost;
/// The Direct3D 11 backend. Targets other than Windows build only its pure parts, for tests.
#[cfg(target_os = "windows")]
pub mod d3d;
#[cfg(all(test, not(target_os = "windows")))]
mod d3d;
mod damage;
mod draw_plan;
mod frame;
/// Rectangles and sizes in physical pixels.
pub mod geometry;
mod glass;
mod hash;
/// GPU instance structs, one per primitive kind, built from a [`Scene`](scene::Scene).
pub mod instances;
mod lines;
#[cfg(target_vendor = "apple")]
pub mod metal;
mod pack;
mod picture_plan;
mod pipelines;
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
mod purge;
pub mod renderer_config;
/// What a developer reads of a frame: [`FrameReport`](report::FrameReport).
pub mod report;
/// The display list: primitives, clips, layers and batches.
pub mod scene;
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
mod shaders;
mod staging;
pub mod testing;
mod upload_plan;
mod vertex_format;
#[cfg(not(target_os = "ios"))]
pub mod vulkan;
mod warnings;

#[cfg(test)]
mod alloc_count;
#[cfg(all(test, any(target_os = "linux", target_vendor = "apple")))]
mod glass_photos;
#[cfg(all(test, any(target_os = "linux", target_vendor = "apple")))]
mod glass_scenes;
mod identity;
#[cfg(test)]
mod test_support;
