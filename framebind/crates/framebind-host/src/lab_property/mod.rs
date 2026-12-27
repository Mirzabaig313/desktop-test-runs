//! The lab property `debug.framebind.renderer`: one system property that switches renderer
//! measures and stages for a lab run, on the same release APK, without a rebuild.
//!
//! It is hostile input (guideline 38): any process that can run `adb shell setprop` can set it.
//! It is read only in a build with the crate's `lab` feature, which no app that ships has, and there
//! only by an app that passed `RendererConfig::with_lab_override(true)`. The
//! iPhone and the Mac take the launch argument `--lab` through the same parser; on a Mac any
//! unsandboxed process of the user can pass it. A lab root replaces the app's normal root, so an
//! unlock screen there is skipped unless the lab root builds it too, and an app that ships to
//! users leaves the override off. The
//! parser is pure and allocates nothing. It refuses a value of [`MAX_PROP_VALUE_BYTES`] bytes or more
//! and a value with any byte outside printable ASCII, as one count each; otherwise the value is
//! comma-separated `key=value` pairs, and a pair with an unknown key, a bad value or a key that
//! an earlier pair already set is ignored and counted. The host logs the count, never the text
//! (rule 7): `warning=RendererProp count=<n>`.
//!
//! Keys: `coordinates=0|1` (stage 0b off or on; it is on by default, so `0` is the switch that
//! matters), `clamp=0|1` (stage 1, `ClampedClip`, off or on; it is on by default, so `0` is the
//! switch that matters), `partial=0|1` (stage 3, `PartialRedraw`, off or on), `opaque=0|1` (stage 2,
//! `OpaquePath`, off or on; it is on by default, so `0` is the switch that matters),
//! `timing=0|1` (`PresentTiming`, off or on; it is on by default, so `0` is the switch that
//! matters: each present carries the time its frame is wanted at, on a device that lists
//! `VK_GOOGLE_display_timing`),
//! `picture_srgb=0|1` (`PictureSrgbTexture`, off or on: the Vulkan backend draws pictures from
//! `R8G8B8A8_SRGB` textures with shaders that decode nothing, one of the two colour forms a lab run
//! compares; it is off by default, so `1` is the switch that matters),
//! `depth=0|1` (the opaque path's depth choice: `0` forces runs, `1`
//! asks for depth), `present=0|1` (incremental present, for a lab check of the damage the
//! compositor receives: it is on only with `partial=1` and a device that lists
//! `VK_KHR_incremental_present`), `report=0|1` (the frame report),
//! `replay=<1..=MAX_REPLAY_PASSES>` (replay passes per frame),
//! `identity=coordinates|self|clamp|partial|opaque` (which readback check to run; on a device
//! with depth the opaque path is on by default and every app frame is a depth frame, which
//! `coordinates`, `self`, `clamp` and `partial` do not draw, so they count one
//! `IdentityUnavailable` and compare nothing unless the run also sets `opaque=0` or `depth=0`),
//! `glass=again` (every glass backdrop is drawn and blurred again in every frame, and the replay passes run
//! after the frame and draw its glass; `RendererConfig::with_glass_drawn_again`),
//! `retain=1|look` (the retention check: `1` copies the returned swapchain image, `look`
//! captures nothing), `fling=spline` (the app runs flings on the in-tree spline in place of the
//! phone's own scroller, whatever the app chose with `AppConfig::with_fling_curve`; it changes no
//! renderer setting; `host` and any other value are ignored and counted) and
//! `open=s2|s3|s6|s7|s9|glass_weight|https|images|list|list_flings|text|fields` (the screen the app starts
//! on: S2, the card feed at its top; S3, the stacked sheets with the sheet shown; S6 at rest; S7, the transition at its feed;
//! S9, the stacked sheets whose dialog is the island; the calibration scene of the glass weight, drawn for
//! 600 frames; the HTTPS lab screen; the Images page
//! as a screen of its own; or the list page, the same page for the Apple host's own flings, the
//! text page and the page of fields; for an app that gave a
//! lab root with `AppConfig::with_lab_root`; it changes no renderer setting). Any other `open`
//! value, and a valid one in an app with no lab root, is ignored and counted. `dim=blend` goes
//! with `open=s7` only: the app starts on S7 with the navigator's dim drawn as a translucent black
//! layer over the page below, as it was drawn before the navigator darkened that page; it changes
//! no renderer setting. Any other `dim` value, and `dim=blend` beside another screen or none, is
//! ignored and counted, and the screen `open` named still opens.
//!
//! `capture=show` (an Apple host's app hides nothing while the screen is recorded, for a test lab whose own video
//! counts as a recording; it changes no renderer setting, no other host reads it, and any other value is ignored and
//! counted).
//!
//! Two keys are for the desktop hosts: `backend=d3d11|vulkan|warp`
//! (the renderer a desktop host starts with, [`BackendChoice`]) and `display=wayland|x11` (the
//! display server a Linux host connects to, [`DisplayChoice`]). The parser takes them on every
//! host, as it does every key, and [`merge`] hands them back; no Android or Apple code reads
//! them. Any other value is ignored and counted. Neither changes a renderer setting.

use std::ffi::CStr;

use framebind_core::FlingCurve;
use framebind_render::renderer_config::{
    IdentityCheck, RendererConfig, RendererStage, RetentionCheck, StageChoice,
};

use crate::app_config::LabScreen;
use crate::driver::BackendChoice;
use crate::statistics::MAX_PROP_VALUE_BYTES;

/// The system property the Android host reads once, when the host is created.
pub const LAB_PROPERTY: &CStr = c"debug.framebind.renderer";

/// The most replay passes the lab property may ask for in one frame, which is the backend's
/// own limit. A value outside `1..=MAX_REPLAY_PASSES` is ignored and counted.
pub use framebind_render::renderer_config::MAX_REPLAY_PASSES;

/// How the navigator draws its dim, as `dim` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimDraw {
    /// `dim=blend`: a translucent black layer over the page below, as the navigator drew it
    /// before it darkened the page.
    Blend,
}

/// The display server a Linux host connects to, as `display` names it. No
/// Android or Apple code reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayChoice {
    /// `display=wayland`.
    Wayland,
    /// `display=x11`.
    X11,
}

/// What a lab property value sets: each key that was given and accepted, and how many pairs
/// were ignored.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LabProperty {
    /// `coordinates`: stage 0b off or on (it is on by default).
    pub coordinates: Option<bool>,
    /// `clamp`: stage 1 (`RendererStage::ClampedClip`) off or on (it is on by default).
    pub clamp: Option<bool>,
    /// `partial`: stage 3 (`RendererStage::PartialRedraw`) off or on. On a device with depth the
    /// opaque path is on by default, and its depth frames take the whole surface, so the stage
    /// redraws in full unless the run also sets `opaque=0` or `depth=0`.
    pub partial: Option<bool>,
    /// `opaque`: stage 2 (`RendererStage::OpaquePath`) off or on (it is on by default).
    pub opaque: Option<bool>,
    /// `timing`: present times (`RendererStage::PresentTiming`) off or on (it is on by default).
    pub timing: Option<bool>,
    /// `picture_srgb`: the picture colour form of `RendererStage::PictureSrgbTexture` off or on
    /// (it is off by default).
    pub picture_srgb: Option<bool>,
    /// `depth`: the depth choice of the opaque path, `0` to force runs and `1` to ask for
    /// depth. [`LabProperty::apply`] sets it on the config with `RendererConfig::with_depth`.
    pub depth: Option<bool>,
    /// `present`: incremental present off or on. [`LabProperty::apply`] sets it on the config
    /// with `RendererConfig::with_incremental_present`.
    pub present: Option<bool>,
    /// `report`: the frame report off or on.
    pub report: Option<bool>,
    /// `replay`: replay passes per frame, in `1..=MAX_REPLAY_PASSES`. [`LabProperty::apply`]
    /// sets it on the config with `RendererConfig::with_replay_passes`.
    pub replay: Option<u8>,
    /// `identity`: the readback check to run (`coordinates`, `self`, `clamp`, `partial` or
    /// `opaque`). On a device with depth, the first four count one `IdentityUnavailable` and
    /// compare nothing unless the run also sets `opaque=0` or `depth=0`.
    /// [`LabProperty::apply`] sets it on the config with `RendererConfig::with_identity_check`.
    pub identity: Option<IdentityCheck>,
    /// `retain`: the retention check to run. [`LabProperty::apply`] sets it on the config with
    /// `RendererConfig::with_retention_check`.
    pub retain: Option<RetentionCheck>,
    /// `glass`: every glass backdrop drawn again in every frame; only `again` is accepted.
    /// [`LabProperty::apply`] sets it on the config with `RendererConfig::with_glass_drawn_again`.
    pub glass_again: Option<bool>,
    /// `open`: the screen the app starts on. [`LabProperty::apply`] leaves it alone: it is not
    /// a renderer setting, and [`merge`] hands it back for the host to give to the app.
    pub open: Option<LabScreen>,
    /// `fling`: the fling curve the app uses; only `spline` is accepted. [`LabProperty::apply`]
    /// leaves it alone: it is not a renderer setting, and [`merge`] hands it back for the host
    /// to give to the app.
    pub fling: Option<FlingCurve>,
    /// `dim`: how the navigator draws its dim; only `blend` is accepted. [`LabProperty::apply`]
    /// leaves it alone: it is not a renderer setting. [`merge`] turns `open=s7` with it into
    /// `LabScreen::TransitionBlendedDim`, and counts it as ignored beside any other screen or
    /// none.
    pub dim: Option<DimDraw>,
    /// `capture`: the app hides nothing in a capture; only `show` is accepted. [`LabProperty::apply`]
    /// leaves it alone: `AppConfig::apply_lab_start` reads it.
    pub show_in_capture: Option<bool>,
    /// `backend`: the renderer a desktop host starts with. [`LabProperty::apply`] leaves it
    /// alone: it is not a renderer setting, and [`merge`] hands it back.
    pub backend: Option<BackendChoice>,
    /// `display`: the display server a Linux host connects to. [`LabProperty::apply`] leaves it
    /// alone, and [`merge`] hands it back.
    pub display: Option<DisplayChoice>,
    /// Pairs ignored (or `1` for a value refused whole).
    pub ignored: u32,
}

/// Reads a lab property `value` (its bytes without the NUL). Pure, and allocates nothing.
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
    /// Whether the value chose where the app starts (`open`, `dim`), whether the frame report
    /// is on (`report`) or that a capture shows the app (`capture`), and holds nothing else: no other key and no ignored pair.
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

    /// Sets the key `pair` (`key=value`) names. False, leaving everything as it was, for a pair
    /// with no `=`, an unknown key, a bad value, or a key already set.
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

    /// `config` with the stage choices, the opaque path's depth choice, incremental present, the
    /// frame report, the replay passes, the readback check, the retention check and the glass drawn
    /// again this value gave; the keys that were not given leave it as it was.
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

/// A stage the property set explicitly: `On`, or `Off` (not `Default`, which follows the state).
fn stage_choice(on: bool) -> StageChoice {
    if on {
        StageChoice::On
    } else {
        StageChoice::Off
    }
}

/// Stores `value` in `slot` when it is a good value and the slot is still empty.
fn set_once<T>(slot: &mut Option<T>, value: Option<T>) -> bool {
    match (slot.is_none(), value) {
        (true, Some(value)) => {
            *slot = Some(value);
            true
        }
        _ => false,
    }
}

/// `0` or `1`, nothing else.
fn flag(value: &[u8]) -> Option<bool> {
    match value {
        b"0" => Some(false),
        b"1" => Some(true),
        _ => None,
    }
}

/// A whole number in `1..=MAX_REPLAY_PASSES` written in digits, with no sign and no leading
/// zero.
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

/// A screen's name, nothing else: the screens are a fixed set, and each name is exact.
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

/// `spline`, nothing else: the platform's scroller is the default, so the key only has the one
/// switch to turn.
fn fling_curve(value: &[u8]) -> Option<FlingCurve> {
    (value == b"spline").then_some(FlingCurve::Spline)
}

/// `blend`, nothing else: the darkened page is the default, so the key only has the one switch
/// to turn.
fn dim_draw(value: &[u8]) -> Option<DimDraw> {
    (value == b"blend").then_some(DimDraw::Blend)
}

/// `d3d11`, `vulkan` or `warp`, nothing else; each name is exact.
fn backend_choice(value: &[u8]) -> Option<BackendChoice> {
    match value {
        b"d3d11" => Some(BackendChoice::Direct3D11),
        b"vulkan" => Some(BackendChoice::Vulkan),
        b"warp" => Some(BackendChoice::Warp),
        _ => None,
    }
}

/// `wayland` or `x11`, nothing else; each name is exact.
fn display_choice(value: &[u8]) -> Option<DisplayChoice> {
    match value {
        b"wayland" => Some(DisplayChoice::Wayland),
        b"x11" => Some(DisplayChoice::X11),
        _ => None,
    }
}

/// The screen `open` and `dim` name together, and how many of the two keys are not applied:
/// `dim=blend` turns S7 into its blended-dim start, and beside any other screen or none it does
/// nothing.
fn screen_with_dim(open: Option<LabScreen>, dim: Option<DimDraw>) -> (Option<LabScreen>, u32) {
    match (open, dim) {
        (Some(LabScreen::Transition), Some(DimDraw::Blend)) => {
            (Some(LabScreen::TransitionBlendedDim), 0)
        }
        (open, Some(DimDraw::Blend)) => (open, 1),
        (open, None) => (open, 0),
    }
}

/// `1` (the byte check) or `look`, nothing else.
fn retention(value: &[u8]) -> Option<RetentionCheck> {
    match value {
        b"1" => Some(RetentionCheck::Bytes),
        b"look" => Some(RetentionCheck::Look),
        _ => None,
    }
}

/// `config` with the lab property `value` applied, the screen `open` and `dim` name together, the
/// curve `fling` named, the desktop's `backend` and `display`, and how many pairs were ignored. A
/// config that does not allow the lab override comes back unchanged with no screen, no curve, no
/// backend, no display and a count of 0: the value is not read.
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

/// What [`merge`] makes of a lab property value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Merged {
    /// The renderer config with the value's renderer keys applied.
    pub renderer: RendererConfig,
    /// The screen `open` and `dim` name together: `open=s7,dim=blend` is
    /// [`LabScreen::TransitionBlendedDim`].
    pub screen: Option<LabScreen>,
    /// The fling curve `fling` named.
    pub fling: Option<FlingCurve>,
    /// The renderer `backend` named, for a desktop host.
    pub backend: Option<BackendChoice>,
    /// The display server `display` named, for a Linux host.
    pub display: Option<DisplayChoice>,
    /// How many pairs were ignored.
    pub ignored: u32,
}

/// The log line for `count` ignored pairs: the count only, never the property's text.
pub fn warning_line(count: u32) -> String {
    format!("warning=RendererProp count={count}")
}

#[cfg(test)]
mod tests;
