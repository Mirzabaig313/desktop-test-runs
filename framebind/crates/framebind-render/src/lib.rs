//! Rendering for Framebind: the [`Scene`](scene::Scene) display list a frame is drawn
//! from, its colours and geometry, the GPU instance types, the [`Backend`](backend::Backend)
//! trait a renderer implements, the Vulkan backend, on Apple targets the Metal backend and on
//! Windows the Direct3D 11 backend.
//!
//! Units: a scene is in physical pixels, origin at the top left; colours are straight sRGB
//! [`Rgba`](color::Rgba), converted to linear premultiplied when instances are built.
//!
//! # What is promised
//!
//! An app uses this crate through `framebind-core`, which re-exports what an app needs:
//! [`Rgba`](color::Rgba), [`ClassCost`](cost::ClassCost), [`FrameCost`](cost::FrameCost),
//! [`GlassCost`](cost::GlassCost), [`FrameReport`](report::FrameReport),
//! [`RendererConfig`](renderer_config::RendererConfig),
//! [`RendererStage`](renderer_config::RendererStage), [`StageChoice`](renderer_config::StageChoice)
//! and [`BackendPreference`](renderer_config::BackendPreference). Those follow the version promise that
//! `framebind-core`'s crate doc states. Everything else here, and the methods whose doc says so, is for
//! Framebind's own crates and may change in any release.

#![warn(missing_docs)]
// Clippy flags every `thread_local!` on Android as "can be made `const`", even one already
// `const { .. }`: the macro expands to the OS-key implementation there and the lint misreads
// it. The host's clippy still runs the lint on the same code.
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
/// The cost model: [`Scene::cost`](scene::Scene::cost) and the [`FrameCost`](cost::FrameCost)
/// it returns, area per shader class.
pub mod cost;
/// The Direct3D 11 backend (Windows only): [`D3dBackend`](d3d::D3dBackend) draws the scenes of the
/// position-coordinate shader set and presents them to a window. Other targets build its pure parts
/// for their tests only.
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
