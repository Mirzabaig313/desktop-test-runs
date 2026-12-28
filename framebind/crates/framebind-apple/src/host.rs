//! The Apple host: what a handle names. It holds `framebind_host`'s `HostCore`, the slot of the
//! layer the renderer draws into, and the log. The exports in `ffi` look the host up, call one of
//! these methods and return its answer.
//!
//! Every value is checked here before it reaches the app: sizes against the texture limit,
//! scales against their range, the frame time against zero.

use std::ffi::c_void;
use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_core::{
    Cursor, Density, FlingConfig, FlingCurve, ImeText, Key, PlatformRequest, PointerButton,
    ScrollInput, ScrollInputPhase,
};
use framebind_host::AppConfig;
use framebind_host::files::HostFiles;
use framebind_host::host::init::init_guarded;
use framebind_host::host::{
    ACTION_CANCEL, ACTION_DOWN, ACTION_POINTER_DOWN, ACTION_UP, AccessibilitySync, HostCore, Log,
    NoAccent, PointerSample, TOOL_TYPE_FINGER, TOOL_TYPE_MOUSE, touch_time,
};
use framebind_host::plugin_halves::ShellPlugins;
use framebind_host::surface::{SurfaceSlot, SurfaceWindow};
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::metal::MetalBackend;
use framebind_render::renderer_config::RendererConfig;

use crate::accessibility::{AppleAccessibility, ElementPort, Hook, PlatformPort};
use crate::assets::AppleAssets;
use crate::back::{BackSwipe, SwipeArgs, SwipePhase, codes_of, finite_in_dp, is_swipe_begin};
use crate::codes::{
    BACK_INVOKED, COVER_UP, CURSOR_DEFAULT, CURSOR_NOT_ALLOWED, CURSOR_POINTER,
    CURSOR_RESIZE_HORIZONTAL, CURSOR_RESIZE_VERTICAL, CURSOR_TEXT, DENSITY_COMPACT, DENSITY_TOUCH,
    DEVICE_IPHONE, DEVICE_OTHER, DISPLAY_INCREASE_CONTRAST, DISPLAY_POWER_SAVING,
    DISPLAY_REDUCE_TRANSPARENCY, EDGE_NONE, KEY_FRAME, KEY_HANDLED, SCROLL_CANCEL,
};
#[cfg(any(test, feature = "lab"))]
use crate::codes::{LAB_FRAME, LAB_OFF, LAB_REST, SCROLL_BEGIN, SCROLL_END, SCROLL_UPDATE};
use crate::content_type::content_type;
use crate::cover::{CoverEvent, PrivacyCover, RendererState};
use crate::ffi::{AccessibilityHookFn, WakeFn};
use crate::fonts::Collected;
use crate::image_decoder::AppleDecoder;
use crate::ime::{self, Traits, WireEditorInfo, WireRect, WireRequest};
use crate::keys::{FieldState, KeyAction, key_action, state_for_menu};
#[cfg(any(test, feature = "lab"))]
use crate::lab::{FLING_DP_PER_S, LabRun, Usage};
use crate::menu;
use crate::scroll::ScrollArgs;
use crate::touch::TouchArgs;
use crate::{MAX_DISPLAY_SCALE, MAX_SURFACE_SIDE_PX, MIN_DISPLAY_SCALE};

/// The display scales taken: `MIN_DISPLAY_SCALE` to `MAX_DISPLAY_SCALE`.
const SCALE_RANGE: RangeInclusive<f32> = MIN_DISPLAY_SCALE..=MAX_DISPLAY_SCALE;

/// Every bit `framebind_host_set_display` names. A call with another bit set is refused whole.
const DISPLAY_BITS: u32 =
    DISPLAY_REDUCE_TRANSPARENCY | DISPLAY_INCREASE_CONTRAST | DISPLAY_POWER_SAVING;

/// The `CURSOR_*` code for a cursor. `Cursor` may grow, so one this host does not know is the
/// arrow.
fn cursor_code(cursor: Cursor) -> i32 {
    match cursor {
        Cursor::Text => CURSOR_TEXT,
        Cursor::Pointer => CURSOR_POINTER,
        Cursor::ResizeHorizontal => CURSOR_RESIZE_HORIZONTAL,
        Cursor::ResizeVertical => CURSOR_RESIZE_VERTICAL,
        Cursor::NotAllowed => CURSOR_NOT_ALLOWED,
        _ => CURSOR_DEFAULT,
    }
}

/// The density a `DENSITY_*` code names and the log line for it, or `None` for another number.
fn density_of(code: i32) -> Option<(Density, &'static str)> {
    match code {
        DENSITY_TOUCH => Some((Density::Touch, "density=touch")),
        DENSITY_COMPACT => Some((Density::Compact, "density=compact")),
        _ => None,
    }
}

/// How long the main thread waits, at the move to the background, for the render thread to run the
/// purge, in milliseconds. A purge takes some milliseconds; its longest single wait, for a drawable
/// or a frame, is a second. UIKit ends an app whose delegate does not return within seconds.
pub(crate) const MAX_BACKGROUND_PURGE_WAIT_MS: u32 = 1_000;

/// The address of the `CAMetalLayer` the renderer draws into. It does not retain the layer: the
/// backend does, for its own life, and the slot drops this only after the backend is gone.
struct LayerWindow(NonNull<c_void>);

impl SurfaceWindow for LayerWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

/// The accessibility adapter, over this build's element port.
type Accessibility = AppleAccessibility<PlatformPort>;

/// What `framebind_host_create` hands out a handle for.
pub(crate) struct AppleHost {
    core: HostCore,
    surface: SurfaceSlot<LayerWindow>,
    accessibility: Accessibility,
    /// When the shell's privacy cover is up.
    cover: PrivacyCover,
    /// Where the cover's clock starts.
    pub(crate) started: Instant,
    /// The layer's width in physical px, 0 while no layer is attached: the width a swipe's
    /// fraction is taken over.
    width_px: u32,
    /// The Back swipe in progress, if any.
    swipe: BackSwipe,
    /// Whether a two-finger horizontal swipe may go back (`framebind_host_trackpad_back`). Off
    /// until the shell says otherwise, so a host that never does (the iPhone) never starts one.
    trackpad_back: bool,
    /// Whether the running swipe began as a trackpad scroll, whose moves and end then come
    /// through `scroll`; a swipe of the left-edge pan comes through `back_swipe` only. It
    /// means something only while `swipe` runs.
    scroll_swipe: bool,
    /// The touches down, a bit per id, as the shell sent them. The mouse's button is one.
    pressed: u32,
    /// Whether the shell's text input view holds the keyboard. While a field has the focus and
    /// this is false, a character is the app's (`FieldState::FocusedBare`).
    text_view: bool,
    /// The editor traits the last start of input carried (none before the first).
    traits: Option<Traits>,
    /// The text of the copy request taken last, until the shell fetches it, the next request is
    /// taken or the host ends. Wiped on each of those.
    held_copy: Option<String>,
    /// What the shell said it runs on (`framebind_host_set_device`): `Some(true)` for an iPhone,
    /// `None` until it says, which counts as not an iPhone. Said once.
    device_iphone: Option<bool>,
    /// The counts of a lab run, on a host started with a lab value.
    #[cfg(any(test, feature = "lab"))]
    lab: Option<LabRun>,
    /// A test's answer to "an iPhone?", in place of the target and the shell's word.
    #[cfg(test)]
    iphone_override: Option<bool>,
    info: Log,
    errors: Log,
}

impl Drop for AppleHost {
    /// On the Mac first a bounded wait for the plugins' platform halves
    /// ([`HostCore::close_plugins`]), since the process ends after a quit: what a half shows
    /// outside the app's window goes before it. On an iPhone and in Mac Catalyst a host's end is
    /// not the process's, and nothing waits. Then the render thread drops the backend, and so lets
    /// go of the layer, before the host goes.
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        self.core.close_plugins();
        self.surface.release(&mut self.core);
        self.wipe_held_copy();
    }
}

/// `w_px` by `h_px` as a size, when each side is from 1 to [`MAX_SURFACE_SIDE_PX`].
fn checked_size(w_px: u32, h_px: u32) -> Option<Size> {
    let usable = |side: u32| (1..=MAX_SURFACE_SIDE_PX).contains(&side);
    (usable(w_px) && usable(h_px)).then_some(Size { w: w_px, h: h_px })
}

/// A Metal backend drawing into `window` at `size`. It logs `metal=apple<n>` (the GPU family), or
/// the error kind.
///
/// # Safety
/// The layer `window` names is a live Objective-C object for the whole call, and the call runs
/// on the thread that owns it (the main thread, for a layer in a view); the shell keeps its own
/// reference until `detach` or `destroy` returns.
unsafe fn metal_backend(
    window: &LayerWindow,
    size: Size,
    config: &RendererConfig,
    info: &Log,
    errors: &Log,
) -> Result<Box<dyn RenderBackend>, RenderError> {
    // SAFETY: the caller's duty is `MetalBackend::new`'s: the layer is live for the call and the
    // call is on its thread. The `SurfaceSlot` keeps the window, and the shell its reference to
    // the layer, until the backend has been dropped (`SurfaceSlot::release` detaches the host
    // first).
    match unsafe { MetalBackend::new(window.0, size, config) } {
        Ok(backend) => {
            info(&format!("metal=apple{}", backend.gpu_family()));
            Ok(Box::new(backend))
        }
        Err(e) => {
            // A fixed word, never the device's code.
            errors(&format!(
                "render_error={}",
                framebind_host::render_thread::error_kind(&e)
            ));
            Err(e)
        }
    }
}

/// The curve this host sets for an app that chose `chosen`: the decay when it chose none (the
/// config's default is `Host`, the platform's own scroller, which this host does not run), and
/// the app's choice otherwise.
fn fling_curve(chosen: FlingCurve) -> FlingCurve {
    match chosen {
        FlingCurve::Host => FlingCurve::Decay,
        other => other,
    }
}

/// The host for `config` with the fonts `collected`: logs `fonts=<faces>` and `fonts_chain=<n>`
/// (and `fonts_skipped=<n>` when a fallback entry was left out, and a warning when the font
/// worker cannot start), then builds the app. A panic while building it is logged
/// as `render_error=AppInit` and gives `None`.
pub(crate) fn create_with(
    config: AppConfig,
    collected: Collected,
    info: Log,
    errors: Log,
) -> Option<AppleHost> {
    let Collected {
        fonts,
        faces,
        skipped,
        chain,
        worker,
    } = collected;
    info(&format!("fonts={faces}"));
    info(&format!("fonts_chain={chain}"));
    if skipped > 0 {
        info(&format!("fonts_skipped={skipped}"));
    }
    if !worker {
        info("warning=FontWorkerUnavailable");
    }
    let curve = fling_curve(config.fling_curve());
    let mut core = init_guarded(&errors, || {
        // No shell of Apple's drains the plugin queue: a call on a channel with no platform half
        // is answered `Missing` at once.
        HostCore::with_shell_plugins(fonts, info.clone(), config, ShellPlugins::None)
    })?;
    // The host runs no platform fling, so the default `Host` curve is the decay; before the
    // first frame, so the first release already uses it. The limits are the framework's defaults.
    let limits = FlingConfig::default();
    core.app_mut()
        .set_fling_config(FlingConfig::new(curve, limits.min_speed, limits.max_speed));
    // UIKit and AppKit show no handle under a plain caret.
    core.app_mut().set_caret_handle(false);
    // `Image::from_file`'s reader; on an iPhone and Mac Catalyst it reads no `fstat`.
    core.app_mut()
        .set_file_reader(Some(Arc::new(HostFiles::new())));
    // `Image::from_bytes`, `from_asset` and `from_file`'s decoder: ImageIO (`image_decoder`).
    core.app_mut()
        .set_image_decoder(Some(Arc::new(AppleDecoder)));
    // `Image::from_asset`'s reader: the bundle's `assets/` folder (`assets`).
    core.app_mut()
        .set_asset_reader(Some(Arc::new(AppleAssets::from_main_bundle())));
    let mut host = AppleHost {
        core,
        surface: SurfaceSlot::default(),
        accessibility: Accessibility::new(PlatformPort::default()),
        cover: PrivacyCover::default(),
        started: Instant::now(),
        width_px: 0,
        swipe: BackSwipe::default(),
        trackpad_back: false,
        scroll_swipe: false,
        pressed: 0,
        text_view: false,
        traits: None,
        held_copy: None,
        device_iphone: None,
        #[cfg(any(test, feature = "lab"))]
        lab: None,
        #[cfg(test)]
        iphone_override: None,
        info,
        errors,
    };
    host.tell_secret_copies();
    Some(host)
}

impl AppleHost {
    /// Writes a fixed failure line to the host's error log.
    pub(crate) fn log_error(&self, line: &str) {
        (self.errors)(line);
    }

    /// Draws into `layer` from now on, at `w_px` by `h_px`; the old layer, if any, is let go
    /// first. False for a size out of range, between [`AppleHost::enter_background`] and the return,
    /// when the system refuses GPU work, or when Metal does not start (logged); the first
    /// layer stays attached and drawing when the size is refused, and is let go when Metal does
    /// not start for the new one (`SurfaceSlot::create` releases it first).
    ///
    /// # Safety
    /// As [`metal_backend`] for `layer`.
    pub(crate) unsafe fn attach_layer(
        &mut self,
        layer: NonNull<c_void>,
        w_px: u32,
        h_px: u32,
    ) -> bool {
        let Some(size) = checked_size(w_px, h_px) else {
            return false;
        };
        if self.surface.is_away() {
            return false;
        }
        // iPhones and Macs can lose the last of a new layer's first frames.
        self.core.draw_again_on_new_surfaces();
        self.cover.attaching();
        let (info, errors) = (&self.info, &self.errors);
        let made = self.surface.create(
            &mut self.core,
            LayerWindow(layer),
            size,
            // SAFETY: the caller's duty.
            |window, size, config| unsafe { metal_backend(window, size, config, info, errors) },
        );
        if self.surface.is_attached() {
            self.width_px = w_px;
        } else {
            // Metal did not start and the old layer, if any, was let go first.
            self.end_swipe();
            self.width_px = 0;
            #[cfg(any(test, feature = "lab"))]
            self.rest_lab();
        }
        made.is_ok()
    }

    /// The layer's size changed. False without a layer or for a size out of range.
    pub(crate) fn resize(&mut self, w_px: u32, h_px: u32) -> bool {
        let Some(size) = checked_size(w_px, h_px) else {
            return false;
        };
        if !self.surface.is_attached() {
            return false;
        }
        self.core.resize(size);
        self.width_px = w_px;
        true
    }

    /// Stops drawing and lets go of the layer; returns after the backend is dropped.
    pub(crate) fn detach_layer(&mut self) {
        self.end_swipe();
        self.surface.release(&mut self.core);
        self.width_px = 0;
        #[cfg(any(test, feature = "lab"))]
        self.rest_lab();
    }

    /// No frames come for a while: a lab run does not count that time as a gap.
    #[cfg(any(test, feature = "lab"))]
    fn rest_lab(&mut self) {
        if let Some(lab) = &mut self.lab {
            lab.rest();
        }
    }

    pub(crate) fn submitted_frames(&self) -> u64 {
        self.core.submitted_frames()
    }

    pub(crate) fn presented_frames(&self) -> u64 {
        self.core.presented_frames()
    }

    pub(crate) fn page_dark(&self) -> bool {
        self.core.page_dark()
    }

    /// One frame at `now_ns`; true when another is wanted. A negative time is not a time on a
    /// monotonic clock and is refused.
    pub(crate) fn frame(&mut self, now_ns: i64) -> bool {
        if now_ns < 0 {
            return false;
        }
        if self.cover.is_masking() {
            // A page at rest draws no frame by itself, and the cover waits for masked ones.
            let (app, due) = self.core.app_and_frame_due();
            app.repaint_all();
            *due = true;
        }
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            self.core.frame(now_ns, &mut self.accessibility)
        }));
        // Also after a panic of the app's code: the wait ends in time whatever the app does.
        self.cover.frame_asked(now_ns, self.core.presented_frames());
        // A wait with no end is for a new renderer, and no frame of this one brings it nearer.
        let wanted = drawn.unwrap_or_else(|panic| resume_unwind(panic))
            || self.cover.masking_ends_ns().is_some();
        #[cfg(any(test, feature = "lab"))]
        if let Some(lab) = &mut self.lab {
            lab.frame(now_ns, wanted);
        }
        wanted
    }

    /// Makes this the host of a lab run, or leaves it an ordinary one for `None`.
    #[cfg(any(test, feature = "lab"))]
    pub(crate) fn set_lab(&mut self, lab: Option<LabRun>) {
        self.lab = lab;
    }

    /// One tick of the shell's lab timer at `time_ns` on the frame clock: logs the lab line, then
    /// makes the next fling of a run that has one, while frames come. A `LAB_*` code; `LAB_OFF`
    /// on a host without a lab run, and nothing for a negative time.
    #[cfg(any(test, feature = "lab"))]
    pub(crate) fn lab_tick(&mut self, time_ns: i64) -> i32 {
        let Some(lab) = &mut self.lab else {
            return LAB_OFF;
        };
        if time_ns < 0 {
            return LAB_REST;
        }
        let line = lab.line(time_ns, self.core.submitted_frames(), Usage::now());
        (self.info)(&line);
        if self.core.frames_come() && lab.take_fling() && self.fling_page(time_ns) {
            LAB_FRAME
        } else {
            LAB_REST
        }
    }

    /// Flings the page up at [`FLING_DP_PER_S`], as a trackpad's two fingers do: a begin and a
    /// move of -1 dp each, then an end with the speed, all through [`AppleHost::scroll`]. The
    /// point is in the middle of the height and at three quarters of the width, which is over the
    /// page beside a sidebar too. True when the app wants a frame.
    #[cfg(any(test, feature = "lab"))]
    fn fling_page(&mut self, time_ns: i64) -> bool {
        let size = self.core.size();
        let dp = self.core.density();
        let mut wanted = false;
        for (phase, dy_px, vy) in [
            (SCROLL_BEGIN, -dp, 0.0),
            (SCROLL_UPDATE, -dp, 0.0),
            (SCROLL_END, 0.0, -FLING_DP_PER_S * dp),
        ] {
            wanted |= self.scroll(ScrollArgs {
                phase,
                x_px: size.w as f32 * 0.75,
                y_px: size.h as f32 * 0.5,
                dx_px: 0.0,
                dy_px,
                vx: 0.0,
                vy,
                time_ns,
            });
        }
        wanted
    }

    /// Sets the shell's wake hook for this host, whose handle is `handle`: it is called with
    /// that number, never an address, so a call after the host's end posts a delivery that
    /// finds no host. `HostCore::set_wake` calls it once at once when a wake is owed.
    pub(crate) fn set_wake(&mut self, handle: i64, wake: WakeFn) {
        self.core.set_wake(Arc::new(move || wake(handle)));
    }

    /// Runs what waits for the main thread (`HostCore::deliver_plugin`). True when something
    /// ran and frames come (`HostCore::frames_come`). With no layer the delivery still runs and
    /// no frame is asked for, as `next_deadline_ns` asks for none then; hidden, the same, unless
    /// the app keeps its text in the background, whose frames go on while hidden.
    pub(crate) fn deliver(&mut self) -> bool {
        let ran = self.core.deliver_plugin();
        ran && self.core.frames_come()
    }

    /// When the app next needs a frame for a timer or a sleeping ticker, in ns on the frame
    /// clock, or -1 for none: nothing can be drawn (no layer) or the app is in the background.
    /// A time the clock cannot hold, a negative one, reads as 0, so -1 stays "none". The end of the cover's
    /// wait for masked frames is one too: a frame that panicked wants no next one.
    pub(crate) fn next_deadline_ns(&self) -> i64 {
        let masking = self.cover.masking_ends_ns();
        self.core
            .next_deadline_ns(&self.accessibility)
            .into_iter()
            .chain(masking.filter(|_| self.core.frames_come()))
            .min()
            .map_or(-1, |deadline| deadline.max(0))
    }

    /// The app is shown (`true`) or hidden (`false`). Hidden, it draws nothing and has no
    /// deadline; `HostCore::foreground` says what each move does. The layer stays: this is the move of
    /// a Mac Catalyst window, which may draw while hidden, and an iPhone leaves with
    /// [`AppleHost::enter_background`]. On both the move to the background returns only once the render
    /// thread has run its purge, or after [`MAX_BACKGROUND_PURGE_WAIT_MS`].
    pub(crate) fn foreground(&mut self, foreground: bool) {
        let bound = Duration::from_millis(u64::from(MAX_BACKGROUND_PURGE_WAIT_MS));
        self.foreground_waiting(foreground, cfg!(target_os = "ios").then_some(bound));
    }

    /// The move to the background on an iPhone, which refuses the app's GPU work once
    /// `sceneDidEnterBackground` has returned: the masked frame, the purge, a wait of at most
    /// [`MAX_BACKGROUND_PURGE_WAIT_MS`] for both, and the layer let go
    /// (`SurfaceSlot::leave_screen`). No layer is attached until [`AppleHost::foreground`] says the
    /// app is shown. False when the privacy cover is up whatever the app chose: the masked frame was not
    /// committed and completed, so the layer may show an earlier one, or the page showed a secret as it
    /// left or shortly before ([`crate::cover::LINGERS`]), also one that this frame was the first to draw.
    pub(crate) fn enter_background(&mut self) -> bool {
        let bound = Duration::from_millis(u64::from(MAX_BACKGROUND_PURGE_WAIT_MS));
        let before = self.cover.leaving();
        let left = catch_unwind(AssertUnwindSafe(|| {
            self.surface
                .leave_screen(&mut self.core, &mut self.accessibility, bound)
        }));
        // The layer is gone, on a panic too; this ends what went with it (a swipe, the width).
        self.detach_layer();
        self.cover.drew(self.core.app().shows_secret());
        let completed = left.unwrap_or_else(|payload| resume_unwind(payload));
        if completed {
            self.cover.masked(before);
        }
        !self.cover.is_up(false)
    }

    /// The scene's move `event` (a `COVER_EVENT_*` code) for the privacy cover, as `COVER_*` bits; an
    /// unknown code changes nothing. `always` is false for an app that opted out of the cover.
    pub(crate) fn cover(&mut self, event: i32, always: bool) -> i32 {
        let Some(event) = CoverEvent::of(event) else {
            return if self.cover.is_up(always) {
                COVER_UP
            } else {
                0
            };
        };
        let renderer = RendererState {
            alive: self.core.presented_frames() != u64::MAX,
            away: self.surface.is_away(),
            secret: self.core.app().shows_secret(),
            at: self.started.elapsed(),
            submitted: self.core.submitted_frames(),
            // Read last: a renderer that just stopped commits no more.
            committed: self.core.progress.presented(),
        };
        self.cover.on(event, always, renderer).bits()
    }

    /// [`AppleHost::foreground`], which waits for the background's purge at most `bound`, when there is
    /// one.
    pub(crate) fn foreground_waiting(&mut self, foreground: bool, bound: Option<Duration>) {
        if foreground {
            self.cover.returned();
            self.surface
                .return_to_screen(&mut self.core, &mut self.accessibility);
        } else {
            let left = catch_unwind(AssertUnwindSafe(|| {
                self.core.foreground(false, &mut self.accessibility);
            }));
            if let Some(bound) = bound {
                self.core.wait_for_purges(bound);
            }
            // A panic of app code goes on only now: the core wiped before it raised it, and the purge
            // it sent needs the wait all the same.
            if let Err(panic) = left {
                resume_unwind(panic);
            }
        }
        #[cfg(any(test, feature = "lab"))]
        self.rest_lab();
    }

    /// One touch of a finger, pen or mouse. True when the app wants a frame. A phase or kind the
    /// shell's header does not name is refused (false); `HostCore::touch` refuses the rest.
    pub(crate) fn touch(&mut self, args: TouchArgs) -> bool {
        let Some(sample) = args.sample() else {
            return false;
        };
        self.note_pressed(&sample);
        self.core.touch(sample, &mut NoAccent)
    }

    /// Follows which touches are down. An id the core refuses is none.
    fn note_pressed(&mut self, sample: &PointerSample) {
        let bit = u32::try_from(sample.pointer)
            .ok()
            .and_then(|id| 1u32.checked_shl(id))
            .unwrap_or(0);
        match sample.action {
            ACTION_DOWN => self.pressed = bit,
            ACTION_POINTER_DOWN => self.pressed |= bit,
            ACTION_UP => self.pressed &= !bit,
            _ => {}
        }
    }

    /// A secondary click of a mouse or a trackpad at (`x_px`, `y_px`), both halves of it: the app
    /// acts at a button's release, and a Mac's menus open at its press. True when the app wants a
    /// frame. A position that is not finite is refused with nothing changed, and so is a click
    /// while a Back swipe runs: the page under it slides away.
    pub(crate) fn secondary_click(&mut self, x_px: f32, y_px: f32, time_ns: i64) -> bool {
        if !(x_px.is_finite() && y_px.is_finite()) || self.swipe.is_running() {
            return false;
        }
        let mut wanted = false;
        for action in [ACTION_DOWN, ACTION_UP] {
            let sample = PointerSample::new(action, 0, TOOL_TYPE_MOUSE, x_px, y_px, time_ns);
            wanted |= self
                .core
                .mouse_button(sample, PointerButton::Secondary, &mut NoAccent);
        }
        wanted
    }

    /// The items of a menu bar that do something now (`menu::enabled_items`).
    pub(crate) fn menu_enabled(&self) -> u32 {
        menu::enabled_items(self.core.app(), self.on_iphone())
    }

    /// One wheel notch or one phase of a trackpad scroll. True when the app wants a frame. A phase
    /// the shell's header does not name, and a value that is not finite, are refused (false) with
    /// nothing changed, not even the last touch time. The time goes the way a touch's does
    /// (`touch_time`) and moves the same last time on: scroll input and touches share one clock.
    ///
    /// A trackpad begin that may be a Back swipe (`back::is_swipe_begin`, trackpad Back on, the
    /// app able to go back) is offered to the app's scroll views first, with their own direction
    /// and nothing else (`App::offer_scroll_begin`): one that takes it keeps the scroll, and
    /// when none does the gesture is a Back swipe, which the rest of its phases move and end.
    /// Every other input goes to `App::scroll_input`.
    pub(crate) fn scroll(&mut self, args: ScrollArgs) -> bool {
        let time_ns = touch_time(self.core.last_touch_ns, args.time_ns);
        if let Some(inputs) = args.rest(time_ns) {
            self.core.last_touch_ns = time_ns;
            return self.stop_glides(inputs);
        }
        let Some(input) = args.input(time_ns) else {
            return false;
        };
        self.core.last_touch_ns = time_ns;
        let cancelled = args.phase == SCROLL_CANCEL;
        let wanted = if let Some(wanted) = self.scroll_into_swipe(&input, cancelled) {
            wanted
        } else if self.is_back_candidate(&input) {
            self.offer_or_swipe(input)
        } else {
            self.core.app_mut().scroll_input(input)
        };
        if wanted {
            self.core.want_frame();
        }
        wanted
    }

    /// Fingers came to rest on the trackpad: `inputs` (`ScrollArgs::rest`) stop what glides under
    /// the pointer. A trackpad's Back swipe that still runs lost its end, so it ends as a new begin
    /// ends it. While a finger or a button is down the press keeps what it drags and nothing is
    /// sent.
    fn stop_glides(&mut self, inputs: [ScrollInput; 4]) -> bool {
        if self.pressed != 0 {
            return false;
        }
        let mut wanted = self.scroll_swipe
            && self.swipe.is_running()
            && self.swipe_phase(SwipePhase::Cancel, 0.0, 0.0);
        for input in inputs {
            wanted |= self.core.app_mut().scroll_input(input);
        }
        if wanted {
            self.core.want_frame();
        }
        wanted
    }

    /// Whether `input` may start a Back swipe on this host now.
    fn is_back_candidate(&self, input: &ScrollInput) -> bool {
        self.trackpad_back && is_swipe_begin(input, self.core.density()) && self.core.can_go_back()
    }

    /// A candidate begin: true when an app scroll view took it (a frame is wanted, as the view
    /// may have stopped what moved), else the begin of a Back swipe. The begin's own move only
    /// picks the gesture: the shell sends it again as the next update, so it is not added.
    fn offer_or_swipe(&mut self, input: ScrollInput) -> bool {
        if self.core.app_mut().offer_scroll_begin(input) {
            return true;
        }
        self.scroll_swipe = true;
        self.swipe_event(SwipePhase::Begin, 0.0, 0.0)
    }

    /// While a swipe that began as a trackpad scroll runs: what `input` does to it, and the
    /// answer of `scroll`. `None` when no such swipe runs or the input is not its business (a
    /// wheel step goes on to the app). A begin ends the swipe, and then goes on as any begin.
    fn scroll_into_swipe(&mut self, input: &ScrollInput, cancelled: bool) -> Option<bool> {
        if !(self.scroll_swipe && self.swipe.is_running()) {
            return None;
        }
        let (phase, dx_px, vx_px_per_s) = match input.phase {
            ScrollInputPhase::Update => (SwipePhase::Move, input.dx_px, 0.0),
            ScrollInputPhase::End { .. } if cancelled => (SwipePhase::Cancel, 0.0, 0.0),
            ScrollInputPhase::End { velocity } => (SwipePhase::End, 0.0, velocity[0]),
            ScrollInputPhase::Begin => {
                self.end_swipe();
                return None;
            }
            _ => return None,
        };
        Some(self.swipe_event(phase, dx_px, vx_px_per_s))
    }

    /// Ends every gesture at `time_ns`, as the system taking the touches away: no tap fires and
    /// no fling starts. True when the app wants a frame.
    pub(crate) fn cancel_touches(&mut self, time_ns: i64) -> bool {
        self.pressed = 0;
        let cancel = PointerSample::new(ACTION_CANCEL, 0, TOOL_TYPE_FINGER, 0.0, 0.0, time_ns);
        self.core.touch(cancel, &mut NoAccent)
    }

    /// The system bars' insets in physical px: left, top, right, bottom (`HostCore::insets`
    /// clamps a negative side to 0 and a huge one to its cap). True when they changed, and then
    /// a frame is asked for, so the new safe area is laid out; false for no change.
    pub(crate) fn insets(&mut self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        let changed = self.core.insets(left, top, right, bottom);
        if changed {
            self.core.want_frame();
        }
        changed
    }

    /// One back event, as `framebind_host`'s `HostCore::back` takes it: true when the app handled
    /// it, and then a frame is wanted. An unknown kind or a progress that is not finite is
    /// dropped (false), and an unknown edge is no edge, as on Android.
    pub(crate) fn back(&mut self, kind: i32, fraction: f32, edge: i32) -> bool {
        self.core.back(kind, fraction, edge, &mut NoAccent)
    }

    /// Whether a back now would be handled by the app. The shell reads it after every call and
    /// every frame, so it allocates nothing.
    pub(crate) fn can_go_back(&self) -> bool {
        self.core.can_go_back()
    }

    /// One phase of a left-edge pan (`BackSwipe::step` is the rule). True when the app handled
    /// the event the phase made, and then a frame is wanted; false for no event, and for a phase
    /// or a value the header does not name (nothing changed). A begin while a swipe runs ends
    /// the old swipe first.
    pub(crate) fn back_swipe(&mut self, args: SwipeArgs) -> bool {
        let Some(checked) = args.checked() else {
            return false;
        };
        if checked.phase == SwipePhase::Begin {
            self.scroll_swipe = false;
        }
        self.swipe_event(checked.phase, checked.dx_px, checked.vx_px_per_s)
    }

    /// Whether a two-finger horizontal swipe may go back from now on.
    pub(crate) fn set_trackpad_back(&mut self, on: bool) {
        self.trackpad_back = on;
    }

    /// One phase of a swipe, either gesture's. A begin, move or end with a value that is not
    /// finite in dp is refused (false, nothing changed), as a cancel never is: it reads none.
    fn swipe_event(&mut self, phase: SwipePhase, dx_px: f32, vx_px_per_s: f32) -> bool {
        let refused = phase != SwipePhase::Cancel
            && !finite_in_dp(&[dx_px, vx_px_per_s], self.core.density());
        if refused {
            return false;
        }
        let mut handled = false;
        if phase == SwipePhase::Begin && self.swipe.is_running() {
            handled |= self.swipe_phase(SwipePhase::Begin, 0.0, 0.0);
        }
        handled | self.swipe_phase(phase, dx_px, vx_px_per_s)
    }

    /// One phase through the rule, and the event it gives to the app.
    fn swipe_phase(&mut self, phase: SwipePhase, dx_px: f32, vx_px_per_s: f32) -> bool {
        let can_go_back = phase == SwipePhase::Begin && self.core.can_go_back();
        let density = self.core.density();
        let event = self.swipe.step(
            phase,
            dx_px,
            vx_px_per_s,
            self.width_px,
            density,
            can_go_back,
        );
        let Some((kind, fraction, edge)) = event.and_then(codes_of) else {
            return false;
        };
        self.back(kind, fraction, edge)
    }

    /// Cancels the swipe in progress, if any: the app was told it started.
    fn end_swipe(&mut self) {
        self.swipe_phase(SwipePhase::Cancel, 0.0, 0.0);
    }

    /// One hardware key press (`keys::key_action` is the rule): the answer's `KEY_HANDLED` bit when
    /// the app took it, and `KEY_FRAME` when a frame is wanted. 0 for a refused call and for a
    /// press the shell passes on to UIKit. With no field focused, an Escape the app does not
    /// take, and Command-[, are Back when the app can go back.
    pub(crate) fn key(
        &mut self,
        key: i32,
        character: u32,
        modifiers: i32,
        repeat: bool,
        soft: bool,
    ) -> i32 {
        let field = self.field_state();
        let menu = field != FieldState::None && self.core.app().menu_keys_wanted();
        let state = state_for_menu(key, character, modifiers, field, menu);
        let Some(action) = key_action(key, character, modifiers, repeat, soft, state) else {
            return 0;
        };
        let handled = match action {
            KeyAction::PassOn => false,
            KeyAction::Back => self.go_back(),
            KeyAction::App(event) => {
                self.core.app_mut().key_event(event)
                    || (event.key == Key::Escape
                        && !event.repeat
                        && field == FieldState::None
                        && self.go_back())
            }
        };
        if !handled {
            return 0;
        }
        self.core.want_frame();
        KEY_HANDLED | KEY_FRAME
    }

    /// What the keyboard's target is doing: no field, a field with the focus, or one that holds
    /// marked text.
    fn field_state(&self) -> FieldState {
        match self.core.app().ime_selection() {
            None => FieldState::None,
            Some((selection, _)) if selection.composing.is_some() => FieldState::Composing,
            Some(_) if self.text_view => FieldState::Focused,
            Some(_) => FieldState::FocusedBare,
        }
    }

    /// The shell tells whether its text input view holds the keyboard (it is first responder).
    pub(crate) fn text_view(&mut self, held: bool) {
        self.text_view = held;
    }

    /// The oldest platform request the shell has not had, or `None`. The shell drains after every
    /// call into the host and every frame, so nothing is allocated when none waits. The text of a
    /// copy, a link or a share is kept for [`AppleHost::request_text`], and the text held before
    /// it is wiped first.
    /// A platform fling is dropped: this host runs the decay itself. Off the iPhone a sensitive
    /// copy and every clear are dropped too, the copy's text wiped (`ime::is_refused`).
    pub(crate) fn take_request(&mut self) -> Option<WireRequest> {
        self.wipe_held_copy();
        loop {
            let (request, _) = self.core.next_request()?;
            // Only a selection change needs the field's config: it says whether a secret's
            // selection is in the request.
            let config = if matches!(request, PlatformRequest::SelectionChanged(_)) {
                self.core.app().input_config()
            } else {
                None
            };
            let Some(mut encoded) = ime::encode(request, &mut self.traits, config.as_ref()) else {
                continue;
            };
            if ime::is_refused(&encoded, self.on_iphone()) {
                // Dropped here, its text wiped (`Request`'s `Drop`); no confirmation comes.
                continue;
            }
            let text = encoded.text.take();
            let text_units = text.as_deref().map_or(0, |t| t.encode_utf16().count());
            self.held_copy = text;
            return Some(WireRequest {
                kind: encoded.kind,
                flags: encoded.flags,
                numbers: encoded.numbers,
                text_units,
            });
        }
    }

    /// Writes the held text (a copy's, a link's or a share's) into `out` as UTF-16 and wipes it:
    /// the units written. -1 when none is held or `out` is shorter than the text (it stays).
    pub(crate) fn request_text(&mut self, out: &mut [u16]) -> i64 {
        let Some(text) = &self.held_copy else {
            return -1;
        };
        let units = text.encode_utf16().count();
        if out.len() < units {
            return -1;
        }
        for (slot, unit) in out.iter_mut().zip(text.encode_utf16()) {
            *slot = unit;
        }
        self.wipe_held_copy();
        i64::try_from(units).unwrap_or(-1)
    }

    /// The shell says what it runs on, a `DEVICE_*` code, once. False for a code the header does
    /// not name and for every call after the first that was taken (nothing changes).
    pub(crate) fn set_device(&mut self, code: i32) -> bool {
        if self.device_iphone.is_some() {
            return false;
        }
        self.device_iphone = match code {
            DEVICE_OTHER => Some(false),
            DEVICE_IPHONE => Some(true),
            _ => return false,
        };
        self.tell_secret_copies();
        true
    }

    /// Tells the app whether this host takes the copy of a shown secret, so a field offers none
    /// that [`AppleHost::take_request`] drops.
    fn tell_secret_copies(&mut self) {
        let taken = self.on_iphone();
        self.core.app_mut().set_secret_copies(taken);
    }

    /// Whether this host hands sensitive copies to the pasteboard: an iPhone device build told by
    /// the shell that it runs on one (`ime::is_iphone`).
    fn on_iphone(&self) -> bool {
        #[cfg(test)]
        if let Some(on) = self.iphone_override {
            return on;
        }
        ime::is_iphone(ime::ON_IPHONE, self.device_iphone)
    }

    fn wipe_held_copy(&mut self) {
        if let Some(mut text) = self.held_copy.take() {
            ime::wipe(&mut text);
        }
    }

    /// The pasteboard's text after a paste request (`HostCore::paste`, which decodes it strictly
    /// and wipes its copy). True when the focused field took it, and then a frame is wanted.
    pub(crate) fn paste(&mut self, units: &[u16]) -> bool {
        self.core.paste(units)
    }

    /// The pasteboard took the copy `serial` (`HostCore::copied`): a cut's text goes now. A
    /// negative serial changes nothing. True when a field changed, and then a frame is wanted.
    pub(crate) fn copied(&mut self, serial: i64) -> bool {
        self.core.copied(serial)
    }

    /// What the focused field asks of the keyboard and where its selection is; `None` without a
    /// focused field.
    pub(crate) fn editor_info(&self) -> Option<WireEditorInfo> {
        let app = self.core.app();
        let config = app.input_config()?;
        let (selection, len) = app.ime_selection()?;
        let (keyboard, return_key, capitalize, flags, _) = ime::editor_traits(&config);
        let n = |v: usize| i64::try_from(v).unwrap_or(i64::MAX);
        let (composing_start, composing_end) = selection
            .composing
            .map_or((-1, -1), |(start, end)| (n(start), n(end)));
        Some(WireEditorInfo {
            keyboard,
            return_key,
            capitalize,
            flags,
            selection_start: n(selection.start),
            selection_end: n(selection.end),
            composing_start,
            composing_end,
            len_utf16: n(len),
        })
    }

    /// The focused field's content type, a `CONTENT_*` code: `CONTENT_NONE` without a focused
    /// field and for a field with no autofill hint.
    pub(crate) fn content_type(&self) -> i32 {
        content_type(self.core.app().input_config().and_then(|c| c.autofill))
    }

    /// One edit from the text system (`ime::edit` checks the values). True when a frame is
    /// wanted (a field took it); a refused call changes nothing.
    pub(crate) fn ime_edit(&mut self, op: i32, text: Option<&[u16]>, a: i64, b: i64) -> bool {
        let Some(edit) = ime::edit(op, text, a, b) else {
            return false;
        };
        self.core.ime_edit(edit)
    }

    /// One text in place of a range (`ime::replacement` checks the values), all of it in the field
    /// that has the focus now (`HostCore::ime_replace`). True when a frame is wanted; a refused
    /// call changes nothing.
    pub(crate) fn ime_replace(
        &mut self,
        op: i32,
        text: &[u16],
        range: (i64, i64),
        select: (i64, i64),
    ) -> bool {
        let Some(asked) = ime::replacement(op, text, range, select) else {
            return false;
        };
        self.core.ime_replace(asked.range, asked.edit, asked.select)
    }

    /// Writes the focused field's text of the UTF-16 range `start..end` into `out`, held to
    /// [`crate::codes::MAX_IME_QUERY_UNITS`] units from `start`: the units written. A secret
    /// answers a bullet per unit (`App::ime_text`). -1 without a focused field, for a negative
    /// offset, an `end` before `start`, and an `out` shorter than the answer. The answer is wiped
    /// once written or refused.
    pub(crate) fn ime_text(&self, start: i64, end: i64, out: &mut [u16]) -> i64 {
        let Some((start, end)) = ime::query_range(start, end) else {
            return -1;
        };
        let end = ime::capped_end(start, end);
        let Some(mut text) = self.core.app().ime_text(ImeText::Range { start, end }) else {
            return -1;
        };
        let units = text.encode_utf16().count();
        let written = if out.len() < units {
            -1
        } else {
            for (slot, unit) in out.iter_mut().zip(text.encode_utf16()) {
                *slot = unit;
            }
            i64::try_from(units).unwrap_or(-1)
        };
        ime::wipe(&mut text);
        written
    }

    /// The box of the UTF-16 range `start..end` of the focused field in window px, or of the
    /// caret for an empty range (`App::ime_rect`, which answers a secret's row only). `None`
    /// without a painted focused field, for a negative offset and an `end` before `start`.
    pub(crate) fn ime_rect(&self, start: i64, end: i64) -> Option<WireRect> {
        let (start, end) = ime::query_range(start, end)?;
        let [x, y, w, h] = self.core.app().ime_rect(start, end)?;
        Some(WireRect { x, y, w, h })
    }

    /// The UTF-16 offset of the focused field nearest to the window point (`x_px`, `y_px`)
    /// (`App::ime_offset_at`, which answers a secret's selection end). -1 without a painted
    /// focused field and for a point that is not finite.
    pub(crate) fn ime_offset_at(&self, x_px: f32, y_px: f32) -> i64 {
        self.core
            .app()
            .ime_offset_at(x_px, y_px)
            .and_then(|offset| i64::try_from(offset).ok())
            .unwrap_or(-1)
    }

    /// The pointer is at (`x_px`, `y_px`) with no button down, at `time_ns` on the frame clock
    /// (`HostCore::hover`). True when a frame is wanted. A position that is not finite is refused
    /// with nothing changed, the last pointer time included.
    pub(crate) fn hover(&mut self, x_px: f32, y_px: f32, time_ns: i64) -> bool {
        self.core.hover(x_px, y_px, time_ns)
    }

    /// The pointer left the window (`HostCore::hover_end`). True when a frame is wanted.
    pub(crate) fn hover_end(&mut self) -> bool {
        self.core.hover_end()
    }

    /// The cursor the element under the pointer asks for, as a `CURSOR_*` code. Allocates nothing.
    pub(crate) fn cursor(&self) -> i32 {
        cursor_code(self.core.cursor())
    }

    /// How close together the app sets its controls, from a `DENSITY_*` code (`HostCore::control_density`).
    /// True when it changed, and then a frame is wanted and `density=<touch|compact>` is logged;
    /// false for no change and for a code the header does not name (nothing changes).
    pub(crate) fn set_density(&mut self, code: i32) -> bool {
        let Some((density, line)) = density_of(code) else {
            return false;
        };
        let changed = self.core.control_density(density);
        if changed {
            self.core.want_frame();
            (self.info)(line);
        }
        changed
    }

    /// Reduce Transparency, Increase Contrast and power saving, from the `DISPLAY_*` bits: each
    /// bit is that setting's whole state, so a bit that is not set turns it off. True when one
    /// changed, and then a frame is wanted and `display=<bits>` is logged (the bits only). A bit
    /// the header does not name refuses the whole call before any setting changes.
    pub(crate) fn set_display(&mut self, flags: u32) -> bool {
        if flags & !DISPLAY_BITS != 0 {
            return false;
        }
        let mut changed = self
            .core
            .reduce_transparency(flags & DISPLAY_REDUCE_TRANSPARENCY != 0);
        changed |= self
            .core
            .increase_contrast(flags & DISPLAY_INCREASE_CONTRAST != 0);
        changed |= self.core.power_saving(flags & DISPLAY_POWER_SAVING != 0);
        if changed {
            self.core.want_frame();
            (self.info)(&format!("display={flags}"));
        }
        changed
    }

    /// Whether the window looks like the one the user works in (`HostCore::window_active`). True
    /// when it changed, and then a frame is wanted and `window_active=<true|false>` is logged.
    pub(crate) fn set_window_active(&mut self, active: bool) -> bool {
        let changed = self.core.window_active(active);
        if changed {
            self.core.want_frame();
            (self.info)(if active {
                "window_active=true"
            } else {
                "window_active=false"
            });
        }
        changed
    }

    /// Whether the window has the keyboard (`HostCore::window_focused`). True when it changed, and
    /// then a frame is wanted and `window_focused=<true|false>` is logged.
    pub(crate) fn set_window_focused(&mut self, focused: bool) -> bool {
        let changed = self.core.window_focused(focused);
        if changed {
            self.core.want_frame();
            (self.info)(if focused {
                "window_focused=true"
            } else {
                "window_focused=false"
            });
        }
        changed
    }

    /// Whether the system says that the screen is recorded, mirrored or shared
    /// (`HostCore::screen_captured`), for the app and for the cover of one that hides all of itself.
    /// True when it changed, and then a frame is wanted and `screen_captured=<true|false>` is logged.
    pub(crate) fn set_captured(&mut self, captured: bool) -> bool {
        // Before the app hears of it: a panic in its code leaves the cover up and the frame wanted.
        let hiding = self.core.capture_hiding();
        let submitted = self.core.submitted_frames();
        if !self.cover.capture(captured, hiding, submitted) {
            return false;
        }
        self.core.want_frame();
        (self.info)(if captured {
            "screen_captured=true"
        } else {
            "screen_captured=false"
        });
        self.core.screen_captured(captured);
        true
    }

    /// The page colour of the dark or light theme (`HostCore::page_color`) as four bytes, red in
    /// the top byte and alpha in the low one. Allocates nothing.
    pub(crate) fn page_color(&self, dark: bool) -> u32 {
        let color = self.core.page_color(dark);
        u32::from_be_bytes([color.0, color.1, color.2, color.3])
    }

    /// Writes `trees=<n> assistive=<0|1>` to the info log: the accessibility trees built so far,
    /// and `assistive` as the shell read it.
    pub(crate) fn accessibility_report(&self, assistive: bool) {
        (self.info)(&format!(
            "trees={} assistive={}",
            self.accessibility.trees_built(),
            u8::from(assistive)
        ));
    }

    /// An invoked Back, when the app can go back: true when it handled it.
    fn go_back(&mut self) -> bool {
        self.core.can_go_back() && self.back(BACK_INVOKED, 0.0, EDGE_NONE)
    }

    /// The display scale, font scale, font weight adjustment and dark setting. A scale or font
    /// scale out of range refuses the whole call: `HostCore::config` would ignore the scale and
    /// still apply the rest.
    pub(crate) fn config(
        &mut self,
        scale: f32,
        font_scale: f32,
        weight_adjustment: i32,
        dark: bool,
    ) -> bool {
        if !SCALE_RANGE.contains(&scale) || !font_scale.is_finite() || font_scale <= 0.0 {
            return false;
        }
        self.core
            .config(scale, font_scale, weight_adjustment, dark, |_, _| {})
    }
}

/// The accessibility exports.
impl AppleHost {
    /// Connects the elements to the host view at `view` and to the shell's hook. False for an
    /// object that is not a view of the port's (`ElementPort::is_view`) and for a second attach,
    /// with nothing kept.
    ///
    /// # Safety
    /// `view` points to a live Objective-C object that stays alive until the host is dropped:
    /// the elements retain it when the system asks for what holds them and for their frames.
    pub(crate) unsafe fn accessibility_attach(
        &mut self,
        view: NonNull<c_void>,
        hook: AccessibilityHookFn,
        context: *mut c_void,
    ) -> bool {
        // SAFETY: the caller's duty: a live object.
        if !unsafe { PlatformPort::is_view(view) } {
            return false;
        }
        self.accessibility.attach(view, Hook::new(hook, context))
    }

    /// Whether an assistive technology runs (`AppleAccessibility::appear`).
    pub(crate) fn accessibility_appear(&mut self, running: bool) {
        self.accessibility.appear(running);
    }

    /// The view's elements, at +0, or null
    /// (`AppleAccessibility::elements`).
    pub(crate) fn accessibility_elements(&mut self) -> *mut c_void {
        let density = self.core.density();
        self.accessibility.elements(self.core.app_mut(), density)
    }

    /// The hit test of the view at a point in its points, at +0, or null
    /// (`AppleAccessibility::hit_test`, which refuses a point that is not finite).
    pub(crate) fn accessibility_hit_test(&mut self, x_pt: f64, y_pt: f64) -> *mut c_void {
        let density = self.core.density();
        self.accessibility
            .hit_test(self.core.app_mut(), density, x_pt, y_pt)
    }

    /// The element the app's focus is on, at +0, or null (`AppleAccessibility::focused`).
    pub(crate) fn accessibility_focused(&mut self) -> *mut c_void {
        let density = self.core.density();
        self.accessibility.focused(self.core.app_mut(), density)
    }

    /// Runs the queued actions and syncs (`AppleAccessibility::flush`). Returns the step that posts
    /// the notifications, which the caller runs once its guard of this host is gone.
    pub(crate) fn accessibility_flush(&mut self) -> impl FnOnce() + use<> {
        let density = self.core.density();
        let flushed = self.accessibility.flush(self.core.app_mut(), density);
        move || flushed.post()
    }

    /// Whether the flush just made wants a frame (`AppleAccessibility::take_frame_wanted`), which
    /// the host then owes.
    pub(crate) fn take_accessibility_frame(&mut self) -> bool {
        let wanted = self.accessibility.take_frame_wanted();
        if wanted {
            self.core.want_frame();
        }
        wanted
    }
}

/// What the tests reach that no export gives: a backend of their own in the slot the layer
/// export fills, and the core.
#[cfg(test)]
impl AppleHost {
    /// Whether the next frame is wanted whatever the app says.
    pub(crate) fn owes_a_frame(&mut self) -> bool {
        *self.core.app_and_frame_due().1
    }

    /// Draws into `backend` at `size` from now on, through the slot `attach_layer` uses. The
    /// window is no layer: it holds an address that nothing reads.
    pub(crate) fn attach_backend(&mut self, size: Size, backend: Box<dyn RenderBackend>) {
        self.cover.attaching();
        let made = self.surface.create(
            &mut self.core,
            LayerWindow(NonNull::dangling()),
            size,
            |_, _, _| Ok::<_, RenderError>(backend),
        );
        assert!(made.is_ok(), "a given backend attaches");
        self.width_px = size.w;
    }

    pub(crate) fn core_mut(&mut self) -> &mut HostCore {
        &mut self.core
    }

    /// The state the accessibility elements share: a test queues an action in it, as an element
    /// does outside any export, and reads the tree.
    #[cfg(not(target_os = "ios"))]
    pub(crate) fn accessibility_shared(
        &self,
    ) -> std::rc::Rc<crate::accessibility::Shared<crate::test_support::FakeElement>> {
        std::rc::Rc::clone(self.accessibility.shared())
    }

    /// Holds `text` as the copy taken last, as if a copy request had carried it: a copy longer
    /// than an `EditBuffer`'s default limit comes from an app's own `clipboard_copy`, which no
    /// field of the gallery makes.
    pub(crate) fn hold_copy(&mut self, text: String) {
        self.held_copy = Some(text);
    }

    /// Hands sensitive copies over (`on`) or refuses them as an iPhone device does, whatever the
    /// target the tests run on: the iPhone's path, which no test target takes on its own.
    pub(crate) fn pretend_iphone(&mut self, on: bool) {
        self.iphone_override = Some(on);
        self.tell_secret_copies();
    }
}
