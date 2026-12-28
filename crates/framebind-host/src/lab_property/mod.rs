//! Parses the lab property `debug.framebind.renderer`, which switches renderer stages and
//! measurements of an installed app without a rebuild.
//!
//! It is built only with the `lab` feature, and read only if the app allows it
//! (`RendererConfig::with_lab_override`). Anyone with `adb shell`, or on a Mac any unsandboxed
//! process of the user (through the argument `--lab`), can set it. A lab screen replaces the app's
//! root and skips an unlock screen there, so an app for users must leave the override off.
//!
//! The value is a comma-separated list of `key=value` pairs. The keys are the fields of
//! [`LabProperty`]. A pair with an unknown key, a bad value or a repeated key is ignored and
//! counted. A value that is too long or not printable ASCII counts as one. The host logs the count,
//! never the text.

use std::ffi::CStr;

use framebind_core::FlingCurve;
use framebind_render::renderer_config::{
    IdentityCheck, RendererConfig, RendererStage, RetentionCheck, StageChoice,
};

use crate::app_config::LabScreen;
use crate::driver::BackendChoice;
use crate::statistics::MAX_PROP_VALUE_BYTES;

/// Read once, when the Android host is created.
pub const LAB_PROPERTY: &CStr = c"debug.framebind.renderer";

/// The most replay passes per frame.
pub use framebind_render::renderer_config::MAX_REPLAY_PASSES;

/// How the navigator draws its dim (`dim`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimDraw {
    /// A translucent black layer over the page below, instead of a darkened page.
    Blend,
}

/// The display server that a Linux host connects to (`display`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayChoice {
    /// `display=wayland`.
    Wayland,
    /// `display=x11`.
    X11,
}

/// The accepted keys of a lab property, and the number of ignored pairs. Keys that are not renderer
/// settings are not used by [`LabProperty::apply`]. [`merge`] returns them for the host.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LabProperty {
    /// `coordinates=0|1`: `RendererStage::PositionCoordinates`, on by default.
    pub coordinates: Option<bool>,
    /// `clamp=0|1`: `RendererStage::ClampedClip`, on by default.
    pub clamp: Option<bool>,
    /// `partial=0|1`: `RendererStage::PartialRedraw`. Depth frames redraw everything, so on a
    /// device with depth also set `opaque=0` or `depth=0`.
    pub partial: Option<bool>,
    /// `opaque=0|1`: `RendererStage::OpaquePath`, on by default.
    pub opaque: Option<bool>,
    /// `timing=0|1`: `RendererStage::PresentTiming`, on by default.
    pub timing: Option<bool>,
    /// `picture_srgb=0|1`: `RendererStage::PictureSrgbTexture`, off by default.
    pub picture_srgb: Option<bool>,
    /// `depth=0|1`: whether the opaque path uses depth (`RendererConfig::with_depth`).
    pub depth: Option<bool>,
    /// `present=0|1`: incremental present (`RendererConfig::with_incremental_present`). Needs
    /// `partial=1` and `VK_KHR_incremental_present`.
    pub present: Option<bool>,
    /// `report=0|1`: the frame report.
    pub report: Option<bool>,
    /// `replay=<n>`: replay passes per frame, from 1 to `MAX_REPLAY_PASSES`.
    pub replay: Option<u8>,
    /// `identity=coordinates|self|clamp|partial|opaque`: the readback check to run. On a device
    /// with depth, all but `opaque` also need `opaque=0` or `depth=0`, or they count one
    /// `IdentityUnavailable`.
    pub identity: Option<IdentityCheck>,
    /// `retain=1|look`: the retention check to run. `look` captures nothing.
    pub retain: Option<RetentionCheck>,
    /// `glass=again`: draws every glass backdrop again in every frame.
    pub glass_again: Option<bool>,
    /// `open=<screen>`: the screen that the app starts on. See [`LabScreen`].
    pub open: Option<LabScreen>,
    /// `fling=spline`: uses the framework's fling curve instead of the platform's.
    pub fling: Option<FlingCurve>,
    /// `dim=blend`: only valid with `open=s7`, for [`LabScreen::TransitionBlendedDim`].
    pub dim: Option<DimDraw>,
    /// `capture=show`: hides nothing in a screen capture, for a test lab that records its runs.
    /// Used by Apple hosts only (`AppConfig::apply_lab_start`).
    pub show_in_capture: Option<bool>,
    /// `backend=d3d11|vulkan|warp`: the renderer of a Windows host.
    pub backend: Option<BackendChoice>,
    /// `display=wayland|x11`: the display server of a Linux host.
    pub display: Option<DisplayChoice>,
    /// The number of ignored pairs, or 1 for a value refused as a whole.
    pub ignored: u32,
}

/// Parses `value`, without its NUL. Does not allocate.
pub fn parse(value: &[u8]) -> LabProperty {
    let mut parsed = LabProperty::default();
    if value.is_empty() {
        return parsed;
    }
    if value.len() >= MAX_PROP_VALUE_BYTES || !value.iter().all(|b| (0x20..=0x7e).contains(b)) {
        parsed.ignored = 1;
        return parsed;
    }
    for pair in value.split(|b| *b == b',') {
        if !parsed.accept(pair) {
            parsed.ignored = parsed.ignored.saturating_add(1);
        }
    }
    parsed
}

impl LabProperty {
    /// Whether the value has only the keys `open`, `dim`, `report` and `capture`, at least one of
    /// them, and no ignored pair.
    pub(crate) fn chooses_a_start_only(&self) -> bool {
        let start = LabProperty {
            open: self.open,
            dim: self.dim,
            report: self.report,
            show_in_capture: self.show_in_capture,
            ..LabProperty::default()
        };
        start == *self && start != LabProperty::default()
    }

    /// Sets the key of one `key=value` pair. False, without a change, if the pair is ignored.
    fn accept(&mut self, pair: &[u8]) -> bool {
        let Some(at) = pair.iter().position(|b| *b == b'=') else {
            return false;
        };
        let (key, value) = (&pair[..at], &pair[at + 1..]);
        match key {
            b"coordinates" => set_once(&mut self.coordinates, flag(value)),
            b"clamp" => set_once(&mut self.clamp, flag(value)),
            b"partial" => set_once(&mut self.partial, flag(value)),
            b"opaque" => set_once(&mut self.opaque, flag(value)),
            b"timing" => set_once(&mut self.timing, flag(value)),
            b"picture_srgb" => set_once(&mut self.picture_srgb, flag(value)),
            b"depth" => set_once(&mut self.depth, flag(value)),
            b"present" => set_once(&mut self.present, flag(value)),
            b"report" => set_once(&mut self.report, flag(value)),
            b"replay" => set_once(&mut self.replay, replay_passes(value)),
            b"identity" => set_once(&mut self.identity, identity(value)),
            b"retain" => set_once(&mut self.retain, retention(value)),
            b"glass" => set_once(&mut self.glass_again, (value == b"again").then_some(true)),
            b"open" => set_once(&mut self.open, screen(value)),
            b"fling" => set_once(&mut self.fling, fling_curve(value)),
            b"dim" => set_once(&mut self.dim, dim_draw(value)),
            b"capture" => set_once(
                &mut self.show_in_capture,
                (value == b"show").then_some(true),
            ),
            b"backend" => set_once(&mut self.backend, backend_choice(value)),
            b"display" => set_once(&mut self.display, display_choice(value)),
            _ => false,
        }
    }

    /// Applies the given renderer keys to `config`.
    pub fn apply(&self, config: RendererConfig) -> RendererConfig {
        let mut config = config;
        if let Some(on) = self.coordinates {
            config = config.with_stage(RendererStage::PositionCoordinates, stage_choice(on));
        }
        if let Some(on) = self.clamp {
            config = config.with_stage(RendererStage::ClampedClip, stage_choice(on));
        }
        if let Some(on) = self.partial {
            config = config.with_stage(RendererStage::PartialRedraw, stage_choice(on));
        }
        if let Some(on) = self.opaque {
            config = config.with_stage(RendererStage::OpaquePath, stage_choice(on));
        }
        if let Some(on) = self.timing {
            config = config.with_stage(RendererStage::PresentTiming, stage_choice(on));
        }
        if let Some(on) = self.picture_srgb {
            config = config.with_stage(RendererStage::PictureSrgbTexture, stage_choice(on));
        }
        if let Some(on) = self.depth {
            config = config.with_depth(on);
        }
        if let Some(on) = self.present {
            config = config.with_incremental_present(on);
        }
        if let Some(on) = self.report {
            config = config.with_frame_report(on);
        }
        if let Some(passes) = self.replay {
            config = config.with_replay_passes(passes);
        }
        if let Some(check) = self.identity {
            config = config.with_identity_check(check);
        }
        if let Some(check) = self.retain {
            config = config.with_retention_check(check);
        }
        if let Some(on) = self.glass_again {
            config = config.with_glass_drawn_again(on);
        }
        config
    }
}

/// Never `Default`, since the property sets the stage explicitly.
fn stage_choice(on: bool) -> StageChoice {
    if on {
        StageChoice::On
    } else {
        StageChoice::Off
    }
}

fn set_once<T>(slot: &mut Option<T>, value: Option<T>) -> bool {
    match (slot.is_none(), value) {
        (true, Some(value)) => {
            *slot = Some(value);
            true
        }
        _ => false,
    }
}

fn flag(value: &[u8]) -> Option<bool> {
    match value {
        b"0" => Some(false),
        b"1" => Some(true),
        _ => None,
    }
}

/// From 1 to `MAX_REPLAY_PASSES`, without a sign or a leading zero.
fn replay_passes(value: &[u8]) -> Option<u8> {
    if value.len() > 2 || value.first() == Some(&b'0') || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let passes = value.iter().fold(0u8, |n, digit| n * 10 + (digit - b'0'));
    (1..=MAX_REPLAY_PASSES).contains(&passes).then_some(passes)
}

fn identity(value: &[u8]) -> Option<IdentityCheck> {
    match value {
        b"coordinates" => Some(IdentityCheck::Coordinates),
        b"self" => Some(IdentityCheck::SelfCheck),
        b"clamp" => Some(IdentityCheck::Clamp),
        b"partial" => Some(IdentityCheck::Partial),
        b"opaque" => Some(IdentityCheck::Opaque),
        _ => None,
    }
}

fn screen(value: &[u8]) -> Option<LabScreen> {
    match value {
        b"s2" => Some(LabScreen::CardFeed),
        b"s3" => Some(LabScreen::StackedSheets),
        b"s6" => Some(LabScreen::SmallChangeAtRest),
        b"s7" => Some(LabScreen::Transition),
        b"s9" => Some(LabScreen::IslandDialog),
        b"glass_weight" => Some(LabScreen::GlassWeight),
        b"https" => Some(LabScreen::Https),
        b"images" => Some(LabScreen::Images),
        b"list" => Some(LabScreen::List),
        b"list_flings" => Some(LabScreen::ListFlings),
        b"text" => Some(LabScreen::Text),
        b"fields" => Some(LabScreen::Fields),
        _ => None,
    }
}

/// The platform's scroller is the default, so there is only one other value.
fn fling_curve(value: &[u8]) -> Option<FlingCurve> {
    (value == b"spline").then_some(FlingCurve::Spline)
}

/// The darkened page is the default, so there is only one other value.
fn dim_draw(value: &[u8]) -> Option<DimDraw> {
    (value == b"blend").then_some(DimDraw::Blend)
}

fn backend_choice(value: &[u8]) -> Option<BackendChoice> {
    match value {
        b"d3d11" => Some(BackendChoice::Direct3D11),
        b"vulkan" => Some(BackendChoice::Vulkan),
        b"warp" => Some(BackendChoice::Warp),
        _ => None,
    }
}

fn display_choice(value: &[u8]) -> Option<DisplayChoice> {
    match value {
        b"wayland" => Some(DisplayChoice::Wayland),
        b"x11" => Some(DisplayChoice::X11),
        _ => None,
    }
}

/// The screen that `open` and `dim` name together, and the number of keys ignored: `dim=blend` is
/// only valid with S7.
fn screen_with_dim(open: Option<LabScreen>, dim: Option<DimDraw>) -> (Option<LabScreen>, u32) {
    match (open, dim) {
        (Some(LabScreen::Transition), Some(DimDraw::Blend)) => {
            (Some(LabScreen::TransitionBlendedDim), 0)
        }
        (open, Some(DimDraw::Blend)) => (open, 1),
        (open, None) => (open, 0),
    }
}

fn retention(value: &[u8]) -> Option<RetentionCheck> {
    match value {
        b"1" => Some(RetentionCheck::Bytes),
        b"look" => Some(RetentionCheck::Look),
        _ => None,
    }
}

/// Applies the lab property `value` to `config`. If the config does not allow the lab override, the
/// value is not read and nothing changes.
pub fn merge(config: RendererConfig, value: &[u8]) -> Merged {
    if !config.allows_lab_override() {
        return Merged {
            renderer: config,
            screen: None,
            fling: None,
            backend: None,
            display: None,
            ignored: 0,
        };
    }
    let parsed = parse(value);
    let (screen, misplaced) = screen_with_dim(parsed.open, parsed.dim);
    Merged {
        renderer: parsed.apply(config),
        screen,
        fling: parsed.fling,
        backend: parsed.backend,
        display: parsed.display,
        ignored: parsed.ignored.saturating_add(misplaced),
    }
}

/// The result of [`merge`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Merged {
    pub renderer: RendererConfig,
    /// Set by `open` and `dim` together.
    pub screen: Option<LabScreen>,
    pub fling: Option<FlingCurve>,
    /// For a Windows host.
    pub backend: Option<BackendChoice>,
    /// For a Linux host.
    pub display: Option<DisplayChoice>,
    /// The number of ignored pairs.
    pub ignored: u32,
}

/// The log line for ignored pairs, never with the property's text.
pub fn warning_line(count: u32) -> String {
    format!("warning=RendererProp count={count}")
}

#[cfg(test)]
mod tests;
