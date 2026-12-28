//! [`AppleHost`], what a handle names. The exports in `ffi` look it up and call its methods, which
//! check every value from the shell before it reaches the app.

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
    DISPLAY_REDUCE_MOTION, DISPLAY_REDUCE_TRANSPARENCY, EDGE_NONE, KEY_FRAME, KEY_HANDLED,
    SCROLL_CANCEL,
};
#[cfg(any(test, feature = "lab"))]
use crate::codes::{LAB_FRAME, LAB_OFF, LAB_REST, SCROLL_BEGIN, SCROLL_END, SCROLL_UPDATE};
use crate::content_type::content_type;
use crate::cover::{CoverEvent, PrivacyCover, RendererState};
use crate::ffi::{AccessibilityHookFn, WakeFn};
use crate::fonts::Collected;
use crate::image_decoder::AppleDecoder;
use crate::ime::{self, Traits, WireEditorInfo, WireRect, WireRequest};
use crate::keyboard::KeyboardPlace;
use crate::keys::{FieldState, KeyAction, key_action, state_for_menu};
#[cfg(any(test, feature = "lab"))]
use crate::lab::{FLING_DP_PER_S, LabRun, Usage};
use crate::menu;
use crate::scroll::ScrollArgs;
use crate::touch::TouchArgs;
use crate::{MAX_DISPLAY_SCALE, MAX_SURFACE_SIDE_PX, MIN_DISPLAY_SCALE};

const SCALE_RANGE: RangeInclusive<f32> = MIN_DISPLAY_SCALE..=MAX_DISPLAY_SCALE;

const DISPLAY_BITS: u32 = DISPLAY_REDUCE_TRANSPARENCY
    | DISPLAY_INCREASE_CONTRAST
    | DISPLAY_POWER_SAVING
    | DISPLAY_REDUCE_MOTION;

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

fn density_of(code: i32) -> Option<(Density, &'static str)> {
    match code {
        DENSITY_TOUCH => Some((Density::Touch, "density=touch")),
        DENSITY_COMPACT => Some((Density::Compact, "density=compact")),
        _ => None,
    }
}

/// How long the main thread waits for the render thread's purge at the move to the background, in
/// milliseconds. A purge may wait a second for a drawable or a frame. UIKit ends an app whose
/// delegate does not return within seconds.
pub(crate) const MAX_BACKGROUND_PURGE_WAIT_MS: u32 = 1_000;

/// The address of the `CAMetalLayer` the renderer draws into. It does not retain the layer. The
/// backend does, and the slot drops this after the backend.
struct LayerWindow(NonNull<c_void>);

impl SurfaceWindow for LayerWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

type Accessibility = AppleAccessibility<PlatformPort>;

/// A new Mac window's content where the app sets only the smallest size. The same as
/// `initialContentSize` in `HostWindow.swift`.
const MAC_WINDOW_DP: (u32, u32) = (960, 720);

/// What the app asked for its Mac window's content, in dp. `None` leaves it to the shell.
#[derive(Clone, Copy)]
struct WindowSizes {
    start: Option<(u32, u32)>,
    smallest: Option<(u32, u32)>,
}

pub(crate) struct AppleHost {
    core: HostCore,
    surface: SurfaceSlot<LayerWindow>,
    accessibility: Accessibility,
    cover: PrivacyCover,
    pub(crate) started: Instant,
    /// The layer's width in physical px, or 0 with no layer. A swipe's fraction is taken over it.
    width_px: u32,
    swipe: BackSwipe,
    /// Whether a two-finger horizontal swipe may go back. The iPhone's shell never turns it on.
    trackpad_back: bool,
    /// Whether the running swipe began as a trackpad scroll and not as a left-edge pan. Means
    /// nothing while no swipe runs.
    scroll_swipe: bool,
    /// The safe area's sides as the shell sent them: left, top, right and bottom, in physical px.
    safe_area: [i32; 4],
    /// The height that the soft keyboard covers, in physical px.
    keyboard_px: i32,
    /// The touches that are down, a bit per id.
    pressed: u32,
    /// Whether the shell's text input view holds the keyboard. While a field has the focus without
    /// it, the app types the characters itself.
    text_view: bool,
    /// The editor traits of the last start of input.
    traits: Option<Traits>,
    /// The text of the last copy, link or share request, until the shell fetches it. Wiped then, at
    /// the next request and at the host's end.
    held_copy: Option<String>,
    /// `None` until `framebind_host_set_device`, which counts as not an iPhone.
    device_iphone: Option<bool>,
    window: WindowSizes,
    #[cfg(any(test, feature = "lab"))]
    lab: Option<LabRun>,
    /// A test's answer to [`AppleHost::on_iphone`].
    #[cfg(test)]
    iphone_override: Option<bool>,
    info: Log,
    errors: Log,
}

#[cfg(target_os = "macos")]
impl AppleHost {
    /// The app quits: tells it that it is not shown any more, then gives it its last call
    /// ([`HostCore::window_closes`]). A panic on the way there leaves that call out: the app could
    /// save a half-changed state over a good file.
    pub(crate) fn window_closes(&mut self) {
        self.foreground(false);
        self.core.window_closes();
    }
}

impl Drop for AppleHost {
    /// On the Mac the process ends after a quit, so this first waits, for a bounded time, until the
    /// plugins have taken away what they show outside the app's window. The renderer lets go of the
    /// layer before the host goes.
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        self.core.close_plugins();
        self.surface.release(&mut self.core);
        self.wipe_held_copy();
    }
}

fn checked_size(w_px: u32, h_px: u32) -> Option<Size> {
    let usable = |side: u32| (1..=MAX_SURFACE_SIDE_PX).contains(&side);
    (usable(w_px) && usable(h_px)).then_some(Size { w: w_px, h: h_px })
}

/// Logs `metal=apple<n>`, the GPU family, or the error kind.
///
/// # Safety
/// The layer `window` names is a live Objective-C object for the whole call, and the call runs on
/// the thread that owns it. The shell keeps its own reference until `detach` or `destroy` returns.
unsafe fn metal_backend(
    window: &LayerWindow,
    size: Size,
    config: &RendererConfig,
    info: &Log,
    errors: &Log,
) -> Result<Box<dyn RenderBackend>, RenderError> {
    // SAFETY: the caller's duty is `MetalBackend::new`'s. The window and the shell's reference to
    // the layer outlive the backend: `SurfaceSlot::release` detaches the host first.
    match unsafe { MetalBackend::new(window.0, size, config) } {
        Ok(backend) => {
            info(&format!("metal=apple{}", backend.gpu_family()));
            Ok(Box::new(backend))
        }
        Err(e) => {
            // The kind only, never the device's code.
            errors(&format!(
                "render_error={}",
                framebind_host::render_thread::error_kind(&e)
            ));
            Err(e)
        }
    }
}

/// This host has no platform fling, so the config's default, `Host`, becomes the decay.
fn fling_curve(chosen: FlingCurve) -> FlingCurve {
    match chosen {
        FlingCurve::Host => FlingCurve::Decay,
        other => other,
    }
}

/// Builds the app over `collected`'s fonts. A panic while building it is logged as
/// `render_error=AppInit` and gives `None`.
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
    let window = WindowSizes {
        start: config.__window_size_or(MAC_WINDOW_DP),
        smallest: config.min_window_size_dp(),
    };
    let mut core = init_guarded(&errors, || {
        // The shell has no plugins of its own. A call on a channel with no platform half is
        // answered `Missing` at once.
        HostCore::with_shell_plugins(fonts, info.clone(), config, ShellPlugins::None)
    })?;
    let limits = FlingConfig::default();
    core.app_mut()
        .set_fling_config(FlingConfig::new(curve, limits.min_speed, limits.max_speed));
    // UIKit and AppKit show no handle under a plain caret.
    core.app_mut().set_caret_handle(false);
    core.app_mut()
        .set_file_reader(Some(Arc::new(HostFiles::new())));
    core.app_mut()
        .set_image_decoder(Some(Arc::new(AppleDecoder)));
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
        safe_area: [0; 4],
        keyboard_px: 0,
        pressed: 0,
        text_view: false,
        traits: None,
        held_copy: None,
        device_iphone: None,
        window,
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
    /// The start size of the window's content, or the smallest one, if the app asked for it.
    pub(crate) fn window_size(&self, smallest: bool) -> Option<WireRect> {
        let asked = if smallest {
            self.window.smallest
        } else {
            self.window.start
        };
        // At most 4,096, which an `f32` holds exactly.
        asked.map(|(width, height)| WireRect {
            x: 0.0,
            y: 0.0,
            w: width as f32,
            h: height as f32,
        })
    }

    pub(crate) fn log_error(&self, line: &str) {
        (self.errors)(line);
    }

    /// Draws into `layer` from now on. False for a size out of range, in the background and when
    /// Metal does not start. A refused size keeps the old layer drawing. When Metal does not start,
    /// the old layer is already let go.
    ///
    /// # Safety
    /// As for [`metal_backend`].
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
            // Metal did not start, and the old layer is gone.
            self.end_swipe();
            self.width_px = 0;
            #[cfg(any(test, feature = "lab"))]
            self.rest_lab();
        }
        made.is_ok()
    }

    /// False without a layer or for a size out of range.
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

    /// Returns after the backend is dropped.
    pub(crate) fn detach_layer(&mut self) {
        self.end_swipe();
        self.surface.release(&mut self.core);
        self.width_px = 0;
        #[cfg(any(test, feature = "lab"))]
        self.rest_lab();
    }

    /// No frames come for a while. A lab run does not count that time as a gap.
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

    /// Draws one frame. True when another is wanted. A negative time is refused.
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
        // Also after a panic of the app's code: a choice for a capture holds in this frame, one that
        // a timer made in it too, and the cover's wait ends.
        self.follow_capture_choice();
        self.cover.frame_asked(now_ns, self.core.presented_frames());
        // A wait with no end is for a new renderer, and no frame of this one ends it.
        let wanted = drawn.unwrap_or_else(|panic| resume_unwind(panic))
            || self.cover.masking_ends_ns().is_some();
        #[cfg(any(test, feature = "lab"))]
        if let Some(lab) = &mut self.lab {
            lab.frame(now_ns, wanted);
        }
        wanted
    }

    /// `None` makes this an ordinary host.
    #[cfg(any(test, feature = "lab"))]
    pub(crate) fn set_lab(&mut self, lab: Option<LabRun>) {
        self.lab = lab;
    }

    /// Logs the lab line, then starts the next fling of a run that has one. A `LAB_*` code.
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

    /// Flings the page up at [`FLING_DP_PER_S`] as a trackpad does. The point is at three quarters
    /// of the width, which is over the page beside a sidebar too.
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

    /// `wake` gets the handle, never an address, so a call after the host's end finds no host. A
    /// wake that is already owed is sent at once.
    pub(crate) fn set_wake(&mut self, handle: i64, wake: WakeFn) {
        self.core.set_wake(Arc::new(move || wake(handle)));
    }

    /// Runs what waits for the main thread, also with no layer. True when something ran and frames
    /// come.
    pub(crate) fn deliver(&mut self) -> bool {
        let ran = self.core.deliver_plugin();
        ran && self.core.frames_come()
    }

    /// When the app next needs a frame, in ns on the frame clock, or -1 for none. The end of the
    /// cover's wait counts too, since a frame that panicked asks for no next one.
    pub(crate) fn next_deadline_ns(&self) -> i64 {
        let masking = self.cover.masking_ends_ns();
        self.core
            .next_deadline_ns(&self.accessibility)
            .into_iter()
            .chain(masking.filter(|_| self.core.frames_come()))
            .min()
            .map_or(-1, |deadline| deadline.max(0))
    }

    /// Shows or hides the app. Hiding keeps the layer, as a Mac Catalyst window may draw while
    /// hidden. An iPhone leaves with [`AppleHost::enter_background`]. On both, hiding waits at most
    /// [`MAX_BACKGROUND_PURGE_WAIT_MS`] for the render thread's purge.
    pub(crate) fn foreground(&mut self, foreground: bool) {
        let bound = Duration::from_millis(u64::from(MAX_BACKGROUND_PURGE_WAIT_MS));
        self.foreground_waiting(foreground, cfg!(target_os = "ios").then_some(bound));
    }

    /// An iPhone's move to the background, where the system refuses GPU work once
    /// `sceneDidEnterBackground` has returned. Draws the masked frame, purges, waits at most
    /// [`MAX_BACKGROUND_PURGE_WAIT_MS`] for both and lets go of the layer.
    ///
    /// False when the privacy cover is up whatever the app chose: the masked frame did not
    /// complete, so the layer may show an earlier one, or the page showed a secret as it left or
    /// shortly before ([`crate::cover::LINGERS`]).
    pub(crate) fn enter_background(&mut self) -> bool {
        let bound = Duration::from_millis(u64::from(MAX_BACKGROUND_PURGE_WAIT_MS));
        let before = self.cover.leaving();
        let left = catch_unwind(AssertUnwindSafe(|| {
            self.surface
                .leave_screen(&mut self.core, &mut self.accessibility, bound)
        }));
        // The layer is gone, on a panic too. This ends the swipe and clears the width.
        self.detach_layer();
        self.follow_capture_choice();
        self.cover.drew(self.core.app().shows_secret());
        let completed = left.unwrap_or_else(|payload| resume_unwind(payload));
        if completed {
            self.cover.masked(before);
        }
        !self.cover.is_up(false)
    }

    /// Tells the privacy cover the `COVER_EVENT_*` code `event` and returns `COVER_*` bits. An
    /// unknown code changes nothing. `always` is false for an app that opted out of the cover.
    pub(crate) fn cover(&mut self, event: i32, always: bool) -> i32 {
        let Some(event) = CoverEvent::of(event) else {
            return if self.cover.is_up(always) {
                COVER_UP
            } else {
                0
            };
        };
        self.follow_capture_choice();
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

    /// [`AppleHost::foreground`] with a wait of at most `bound` for the background's purge.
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
            // Raised only now: the core sent the purge before the app's code panicked, and that
            // needs the wait.
            if let Err(panic) = left {
                resume_unwind(panic);
            }
        }
        #[cfg(any(test, feature = "lab"))]
        self.rest_lab();
    }

    /// True when the app wants a frame. An unknown phase or kind is refused.
    pub(crate) fn touch(&mut self, args: TouchArgs) -> bool {
        let Some(sample) = args.sample() else {
            return false;
        };
        self.note_pressed(&sample);
        self.core.touch(sample, &mut NoAccent)
    }

    /// Follows which touches are down. An id out of range is ignored.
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

    /// Sends both halves of the click: the app acts at a button's release, and a Mac's menus open
    /// at its press. Refused for a position that is not finite, and while a Back swipe moves the
    /// page.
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

    pub(crate) fn menu_enabled(&self) -> u32 {
        menu::enabled_items(self.core.app(), self.on_iphone())
    }

    /// One wheel notch or one phase of a trackpad scroll. True when the app wants a frame. An
    /// unknown phase and a value that is not finite change nothing. The time shares the touches'
    /// clock.
    ///
    /// A trackpad begin that may be a Back swipe is offered to the app's scroll views first. When
    /// none takes it, the rest of the gesture moves and ends the swipe.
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

    /// Fingers rest on the trackpad: `inputs` stop what glides under the pointer. A trackpad's Back
    /// swipe that still runs lost its end, and is cancelled. While a finger or a button is down, it
    /// keeps what it drags and nothing is sent.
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

    fn is_back_candidate(&self, input: &ScrollInput) -> bool {
        self.trackpad_back && is_swipe_begin(input, self.core.density()) && self.core.can_go_back()
    }

    /// Gives a possible Back swipe to an app scroll view, or starts the swipe. The begin's own move
    /// is not added, since the shell sends it again with the next update.
    fn offer_or_swipe(&mut self, input: ScrollInput) -> bool {
        if self.core.app_mut().offer_scroll_begin(input) {
            return true;
        }
        self.scroll_swipe = true;
        self.swipe_event(SwipePhase::Begin, 0.0, 0.0)
    }

    /// What `input` does to a swipe that began as a trackpad scroll. `None` when none runs and for
    /// an input that goes on to the app. A begin ends the swipe and goes on.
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

    /// Ends every gesture. No tap fires and no fling starts. True when the app wants a frame.
    pub(crate) fn cancel_touches(&mut self, time_ns: i64) -> bool {
        self.pressed = 0;
        let cancel = PointerSample::new(ACTION_CANCEL, 0, TOOL_TYPE_FINGER, 0.0, 0.0, time_ns);
        self.core.touch(cancel, &mut NoAccent)
    }

    /// The insets of the system bars in physical px. True when they changed, and a frame is wanted.
    pub(crate) fn insets(&mut self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        self.safe_area = [left, top, right, bottom];
        self.apply_insets()
    }

    /// Where the soft keyboard is. True when it covers another height than before, and a frame is
    /// wanted.
    pub(crate) fn keyboard(&mut self, place: KeyboardPlace) -> bool {
        self.keyboard_px = place.covered_px();
        self.apply_insets()
    }

    /// The keyboard counts as a bottom inset, so that the page shrinks above it. The app also gets
    /// its height alone, to tell it from the bars.
    fn apply_insets(&mut self) -> bool {
        let [left, top, right, bottom] = self.safe_area;
        let insets = self
            .core
            .insets(left, top, right, bottom.max(self.keyboard_px));
        let keyboard = self.core.keyboard_inset(self.keyboard_px);
        let changed = insets || keyboard;
        if changed {
            self.core.want_frame();
        }
        changed
    }

    /// One back event. True when the app handled it, and a frame is wanted. An unknown kind and a
    /// progress that is not finite are dropped. An unknown edge is no edge.
    pub(crate) fn back(&mut self, kind: i32, fraction: f32, edge: i32) -> bool {
        self.core.back(kind, fraction, edge, &mut NoAccent)
    }

    /// The shell reads this after every call and every frame, so it allocates nothing.
    pub(crate) fn can_go_back(&self) -> bool {
        self.core.can_go_back()
    }

    /// One phase of a left-edge pan. True when the app handled the event it made. A begin ends a
    /// swipe that still runs.
    pub(crate) fn back_swipe(&mut self, args: SwipeArgs) -> bool {
        let Some(checked) = args.checked() else {
            return false;
        };
        if checked.phase == SwipePhase::Begin {
            self.scroll_swipe = false;
        }
        self.swipe_event(checked.phase, checked.dx_px, checked.vx_px_per_s)
    }

    pub(crate) fn set_trackpad_back(&mut self, on: bool) {
        self.trackpad_back = on;
    }

    /// One phase of a swipe from either gesture. A value that is not finite in dp is refused,
    /// except in a cancel, which reads none.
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

    /// Cancels a running swipe, whose start the app was told.
    fn end_swipe(&mut self) {
        self.swipe_phase(SwipePhase::Cancel, 0.0, 0.0);
    }

    /// One hardware key press, answered with `KEY_HANDLED` and `KEY_FRAME`, or 0 for a press the
    /// shell passes on to UIKit. With no field focused, an Escape the app does not take is Back.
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

    fn field_state(&self) -> FieldState {
        match self.core.app().ime_selection() {
            None => FieldState::None,
            Some((selection, _)) if selection.composing.is_some() => FieldState::Composing,
            Some(_) if self.text_view => FieldState::Focused,
            Some(_) => FieldState::FocusedBare,
        }
    }

    pub(crate) fn text_view(&mut self, held: bool) {
        self.text_view = held;
    }

    /// The oldest platform request the shell has not had. The text of a copy, a link or a share is
    /// kept for [`AppleHost::request_text`], and the text held before is wiped. Platform flings are
    /// dropped, and off the iPhone sensitive copies and clears too.
    pub(crate) fn take_request(&mut self) -> Option<WireRequest> {
        self.wipe_held_copy();
        loop {
            let (request, _) = self.core.next_request()?;
            // Says whether a secret's selection is in the request.
            let config = if matches!(request, PlatformRequest::SelectionChanged(_)) {
                self.core.app().input_config()
            } else {
                None
            };
            let Some(mut encoded) = ime::encode(request, &mut self.traits, config.as_ref()) else {
                continue;
            };
            if ime::is_refused(&encoded, self.on_iphone()) {
                // `Request`'s drop wipes the text.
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

    /// Writes the held text into `out` as UTF-16, wipes it and returns the units written. -1 when
    /// none is held or `out` is too short, and then the text stays.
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

    /// Takes a `DEVICE_*` code once. False for an unknown code and for every later call.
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

    /// Tells the app whether this host takes the copy of a shown secret, so that a field offers
    /// none that [`AppleHost::take_request`] drops.
    fn tell_secret_copies(&mut self) {
        let taken = self.on_iphone();
        self.core.app_mut().set_secret_copies(taken);
    }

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

    /// The pasteboard's text after a paste request. True when the focused field took it.
    pub(crate) fn paste(&mut self, units: &[u16]) -> bool {
        self.core.paste(units)
    }

    /// The pasteboard took the copy `serial`, so a cut removes its text now. True when a field
    /// changed.
    pub(crate) fn copied(&mut self, serial: i64) -> bool {
        self.core.copied(serial)
    }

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

    pub(crate) fn content_type(&self) -> i32 {
        content_type(self.core.app().input_config().and_then(|c| c.autofill))
    }

    /// True when a field took the edit. A refused edit changes nothing.
    pub(crate) fn ime_edit(&mut self, op: i32, text: Option<&[u16]>, a: i64, b: i64) -> bool {
        let Some(edit) = ime::edit(op, text, a, b) else {
            return false;
        };
        self.core.ime_edit(edit)
    }

    /// Replaces a range in the field that has the focus now. True when a frame is wanted. A refused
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

    /// Writes the focused field's text from `start` to `end` into `out`, at most
    /// [`crate::codes::MAX_IME_QUERY_UNITS`] units, and returns the units written. A secret answers
    /// a bullet for each unit. -1 without a focused field, for a bad range and for an `out` that is
    /// too short. The answer's copy here is wiped.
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

    /// The box of the range in window px, or of the caret for an empty range. A secret answers its
    /// row only. `None` without a painted focused field and for a bad range.
    pub(crate) fn ime_rect(&self, start: i64, end: i64) -> Option<WireRect> {
        let (start, end) = ime::query_range(start, end)?;
        let [x, y, w, h] = self.core.app().ime_rect(start, end)?;
        Some(WireRect { x, y, w, h })
    }

    /// The UTF-16 offset nearest to the window point. A secret answers its selection's end. -1
    /// without a painted focused field and for a point that is not finite.
    pub(crate) fn ime_offset_at(&self, x_px: f32, y_px: f32) -> i64 {
        self.core
            .app()
            .ime_offset_at(x_px, y_px)
            .and_then(|offset| i64::try_from(offset).ok())
            .unwrap_or(-1)
    }

    /// True when a frame is wanted. A position that is not finite changes nothing.
    pub(crate) fn hover(&mut self, x_px: f32, y_px: f32, time_ns: i64) -> bool {
        self.core.hover(x_px, y_px, time_ns)
    }

    /// True when a frame is wanted.
    pub(crate) fn hover_end(&mut self) -> bool {
        self.core.hover_end()
    }

    pub(crate) fn cursor(&self) -> i32 {
        cursor_code(self.core.cursor())
    }

    /// True when the `DENSITY_*` code changed the app's density. An unknown code changes nothing.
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

    /// Sets every setting of the `DISPLAY_*` bits: a missing bit turns its setting off. True when
    /// one changed. An unknown bit refuses the whole call.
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
        changed |= self.core.reduce_motion(flags & DISPLAY_REDUCE_MOTION != 0);
        if changed {
            self.core.want_frame();
            (self.info)(&format!("display={flags}"));
        }
        changed
    }

    /// Whether the window looks like the one the user works in. True when it changed.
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

    /// Whether the window has the keyboard. True when it changed.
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

    /// Whether the screen is recorded, mirrored or shared. True when it changed.
    pub(crate) fn set_captured(&mut self, captured: bool) -> bool {
        if captured == self.cover.hears_a_capture() {
            return false;
        }
        // Before the app hears of it, so a panic in its code leaves the cover up and the frame
        // wanted.
        self.tell_cover(captured);
        self.core.want_frame();
        (self.info)(if captured {
            "screen_captured=true"
        } else {
            "screen_captured=false"
        });
        self.core.screen_captured(captured);
        true
    }

    /// Tells the cover what the app hides in a capture now. The app may change it in any call.
    fn follow_capture_choice(&mut self) {
        self.tell_cover(self.cover.hears_a_capture());
    }

    fn tell_cover(&mut self, captured: bool) {
        let (hiding, unmasked) = (self.core.capture_hiding(), self.core.last_unmasked_frame());
        self.cover.capture(captured, hiding, unmasked);
    }

    /// The page colour of a theme, red in the top byte and alpha in the low one.
    pub(crate) fn page_color(&self, dark: bool) -> u32 {
        let color = self.core.page_color(dark);
        u32::from_be_bytes([color.0, color.1, color.2, color.3])
    }

    /// Logs the number of accessibility trees built so far, and `assistive`.
    pub(crate) fn accessibility_report(&self, assistive: bool) {
        (self.info)(&format!(
            "trees={} assistive={}",
            self.accessibility.trees_built(),
            u8::from(assistive)
        ));
    }

    fn go_back(&mut self) -> bool {
        self.core.can_go_back() && self.back(BACK_INVOKED, 0.0, EDGE_NONE)
    }

    /// A scale out of range refuses the whole call. `HostCore::config` alone would still apply the
    /// rest.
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

impl AppleHost {
    /// Connects the elements to the host view and the shell's hook. False for an object that is no
    /// such view and for a second attach.
    ///
    /// # Safety
    /// `view` points to a live Objective-C object that stays alive until the host is dropped. The
    /// elements retain it when the system asks for their parent or their frame.
    pub(crate) unsafe fn accessibility_attach(
        &mut self,
        view: NonNull<c_void>,
        hook: AccessibilityHookFn,
        context: *mut c_void,
    ) -> bool {
        // SAFETY: the caller's duty.
        if !unsafe { PlatformPort::is_view(view) } {
            return false;
        }
        self.accessibility.attach(view, Hook::new(hook, context))
    }

    /// Whether an assistive technology runs.
    pub(crate) fn accessibility_appear(&mut self, running: bool) {
        self.accessibility.appear(running);
    }

    /// The view's elements at +0, or null.
    pub(crate) fn accessibility_elements(&mut self) -> *mut c_void {
        let density = self.core.density();
        self.accessibility.elements(self.core.app_mut(), density)
    }

    /// The element at a point in the view's points at +0, or null.
    pub(crate) fn accessibility_hit_test(&mut self, x_pt: f64, y_pt: f64) -> *mut c_void {
        let density = self.core.density();
        self.accessibility
            .hit_test(self.core.app_mut(), density, x_pt, y_pt)
    }

    /// The element with the app's focus at +0, or null.
    pub(crate) fn accessibility_focused(&mut self) -> *mut c_void {
        let density = self.core.density();
        self.accessibility.focused(self.core.app_mut(), density)
    }

    /// Runs the queued actions and syncs. The caller runs the returned step, which posts the
    /// notifications, once its guard of this host is gone.
    pub(crate) fn accessibility_flush(&mut self) -> impl FnOnce() + use<> {
        let density = self.core.density();
        let flushed = self.accessibility.flush(self.core.app_mut(), density);
        move || flushed.post()
    }

    /// Whether the last flush wants a frame.
    pub(crate) fn take_accessibility_frame(&mut self) -> bool {
        let wanted = self.accessibility.take_frame_wanted();
        if wanted {
            self.core.want_frame();
        }
        wanted
    }
}

#[cfg(test)]
impl AppleHost {
    pub(crate) fn owes_a_frame(&mut self) -> bool {
        *self.core.app_and_frame_due().1
    }

    /// Draws into `backend` through the slot of [`AppleHost::attach_layer`]. Nothing reads the
    /// window's address.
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

    /// Lets a test queue an action as an element does, and read the tree.
    #[cfg(not(target_os = "ios"))]
    pub(crate) fn accessibility_shared(
        &self,
    ) -> std::rc::Rc<crate::accessibility::Shared<crate::test_support::FakeElement>> {
        std::rc::Rc::clone(self.accessibility.shared())
    }

    /// Holds `text` as if a copy request had carried it.
    pub(crate) fn hold_copy(&mut self, text: String) {
        self.held_copy = Some(text);
    }

    /// Takes the iPhone's path for sensitive copies (`on`) or the other one.
    pub(crate) fn pretend_iphone(&mut self, on: bool) {
        self.iphone_override = Some(on);
        self.tell_secret_copies();
    }
}
