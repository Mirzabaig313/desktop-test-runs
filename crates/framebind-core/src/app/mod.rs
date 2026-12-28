//! The app: owns the runtime, the element tree and the text painter, and turns platform input into
//! frames.

mod a11y_mask;
mod a11y_target;
mod adjust;
mod after_paint;
mod autofill;
mod capture;
mod claimed_keys;
mod clipboard;
mod debug;
mod env_and_root;
mod filter;
mod handlers;
mod hit_path;
mod host_settings;
mod host_values;
mod hover;
mod images;
mod ime_geometry;
mod inset;
mod layout_rounds;
mod lifecycle;
mod menu_keys;
mod plugins;
mod pointer_buttons;
mod scroll;
mod secret;
mod shortcut;
#[cfg(test)]
mod test_access;
mod window_requests;
mod wipe;

use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

use framebind_layout::{LayoutFrame, Measure, NodeId};
use framebind_render::color::Rgba;
use framebind_render::scene::{INSTANCE_KINDS, Scene};
use framebind_text::hash::{FxBuildHasher, FxHashMap};
use framebind_text::{CaretMotion, EditBuffer, FirstDraws, TextPainter};

use crate::accessibility::{self, A11yIds, BuiltText, CachedText, FieldText, FocusOrder, Part};
use crate::activation::{self, gated_target};
use crate::animation::{Clock, TickerCall, Timer, after, after_without_lead, clock, frame_time};
use crate::announce::{Announcer, announcer};
use crate::editable::{self, EditGeometry};
use crate::element::{DownCall, Element, ElementId, Elements, TextAdjust, Tree, wipe};
use crate::fling::{HostFlings, host_flings};
use crate::focus_handle::{self, Applied, MAX_FOCUS_TRIES, Synced};
use crate::gesture::{Action, Arena, Axis, PanEvent, TimerKind, participants};
use crate::host_values::HostValues;
use crate::input::{BackEvent, PointerEvent, PointerKind, PointerPhase, SLOP_DP};
use crate::paint::{self, Hit, Lift, Placement};
use crate::plugin::{PluginUi, plugin_ui};
use crate::reactive::{Runtime, Scope, Signal, effect, extension, untrack};
use crate::scroll_input::ScrollRouting;
use crate::semantics::{AccessibilityChange, ScrollStep};
use crate::style::Transform;
use crate::text_input::{
    FieldKeyRules, Goal, ImeEdit, ImeSelection, ImeState, ImeText, InputConfig, InputKind, Key,
    KeyCommand, KeyEvent, Modifiers, Outbox, PlatformRequest, Reported, TextInputSlot,
    ime_selection, key_command, outbox,
};
use crate::ui_channel::{UiInbox, ui_inbox};
use crate::unwind::{drop_panic_payload, keep_first_panic};
#[cfg(doc)]
use crate::view::BuildCx;
use crate::view::{Env, View};
use crate::warnings::{Warning, Warnings, warnings};
use capture::Capture;
use env_and_root::build_env_and_root;
use handlers::{
    activate_slot, back_slot, context_key_slot, double_tap_slot, down_slot, ime_action_slot,
    long_press_at_slot, long_press_drag_slot, long_press_slot, menu_slot, pan_slot, press_slot,
    reveal_slot, scroll_page_slot, tap_at_slot, tap_slot,
};
use hit_path::{hit_path, local, painted_placement, path_placements};
use hover::HoverState;
use pointer_buttons::PointerButtons;
use wipe::WipeAsked;
pub use wipe::wipe_sensitive;

/// What a secret answers the keyboard with, once per UTF-16 unit, as `EditBuffer` does.
const BULLET: char = '\u{2022}';

/// Scales outside this range are clamped. Real screens are about 0.75 to 4.
const MIN_SCALE: f32 = 0.25;
const MAX_SCALE: f32 = 16.0;
/// Phones offer font scales of about 0.85 to 2.
const MIN_FONT_SCALE: f32 = 0.5;
const MAX_FONT_SCALE: f32 = 3.0;
/// Takes any weight to either end of 1..=1000, so a wider adjustment changes nothing more.
const MAX_FONT_WEIGHT_ADJUSTMENT: i32 =
    (framebind_text::weight::MAX - framebind_text::weight::MIN) as i32;

/// The first panic of a touch's `Down` handlers, raised again once all have run.
type DownPanic = Option<Box<dyn std::any::Any + Send>>;

/// A frame signal is written only when a coordinate moved more than this, in dp, so float noise
/// does not wake its effects.
const FRAME_EPSILON_DP: f32 = 1e-3;

/// Flush-and-check rounds per flush. Dropping the focus writes the focus signal, whose effects run
/// in the next round.
const FOCUS_ROUNDS: usize = 3;

/// Room a reveal asks for before and after the caret, in dp.
pub(crate) const REVEAL_MARGIN_DP: f32 = 16.0;

/// A recycled scene with more than this many times the room the last frame needed is dropped, so
/// that one long screen does not keep its memory for good.
const SPARE_SLACK: usize = 4;
/// Room for this many instances of a kind is always kept: about 50 KiB of the largest kind.
const SPARE_FLOOR: usize = 1024;

const DEFAULT_CLEAR_LIGHT: Rgba = Rgba(255, 255, 255, 255);
const DEFAULT_CLEAR_DARK: Rgba = Rgba(0, 0, 0, 255);
/// The focus ring's colour when the element's visual names none.
const DEFAULT_RING_LIGHT: Rgba = Rgba(0, 0, 0, 255);
const DEFAULT_RING_DARK: Rgba = Rgba(255, 255, 255, 255);

fn default_clear(dark: bool) -> Rgba {
    if dark {
        DEFAULT_CLEAR_DARK
    } else {
        DEFAULT_CLEAR_LIGHT
    }
}

/// One frame to draw.
#[non_exhaustive]
pub struct FrameOutput {
    /// What to draw, in physical pixels.
    pub scene: Scene,
    /// The root element's background. White without one, or black when dark.
    pub clear: Rgba,
    /// Whether another frame is wanted: an animation runs, a timer is due within a frame, something
    /// changed while painting, or this frame's layout was cut off (see
    /// [`FrameOutput::effects_capped`]). A finger resting on the screen wants none.
    pub wants_next: bool,
    /// Whether work was dropped since the last frame because effects kept scheduling each other.
    /// The host should log it.
    ///
    /// Also set when this frame's layout still moved [frame signals](crate::BuildCx::frame_signal)
    /// after 3 rounds. The frame is then painted from the last layout, and the next frame
    /// continues. After 8 such frames in a row the layout rests as last painted until something
    /// else changes it.
    pub effects_capped: bool,
    /// Whether the secrets were left out of [`FrameOutput::scene`] for a capture of the screen
    /// ([`Env::secrets_hidden`]). The app may have chosen anew since the paint.
    pub hides_secrets: bool,
}

/// A UI: the element tree built once from a root view, and all that is needed to lay it out, paint
/// it and route input to it. UI thread only.
pub struct App {
    // Fields drop in order. The clones of the runtime's own services go before `rt`, so that `rt`
    // drops the user code in them (timers, reply callbacks, receivers) while it is current.
    clock: Rc<Clock>,
    outbox: Rc<Outbox>,
    flings: Rc<HostFlings>,
    plugins: Rc<PluginUi>,
    ui_inbox: Rc<UiInbox>,
    // Before the tree: effects hold only a `Weak` to it.
    rt: Runtime,
    tree: Rc<RefCell<Tree>>,
    text: TextPainter,
    env: Env,
    viewport: (u32, u32),
    gesture: Arena,
    /// The arena's actions of one pointer event. Kept empty between events, for its room.
    gesture_actions: Vec<Action>,
    gesture_timers: Vec<Timer>,
    /// Arena timers that fired in this frame's tick.
    gesture_fired: Rc<RefCell<Vec<(TimerKind, u64)>>>,
    /// Boxes from the last paint, in paint order. Input hits what the user saw.
    hits: Vec<Hit>,
    /// Working list of `App::run_tickers`.
    ticker_calls: Cell<Vec<TickerCall>>,
    /// Working list of `App::publish_edit_geometry`.
    edit_geometry: Cell<Vec<(Signal<EditGeometry>, EditGeometry)>>,
    /// The list the next paint fills. Swapped with `hits` afterwards.
    spare_hits: Vec<Hit>,
    walk: paint::Walk,
    /// Where each element in `hits` was painted.
    placements: FxHashMap<ElementId, Placement>,
    /// Where each element on the current gesture's hit path was painted at its `Down`.
    down_placements: FxHashMap<ElementId, Placement>,
    /// Owns the env signals. The view has a child scope, so disposing the view's scope leaves the
    /// env.
    _env_scope: Scope,
    /// Whether some flush since the last frame was capped.
    capped: Cell<bool>,
    /// Whether the last layout was cut off with frame signals that still differ.
    frames_unpublished: bool,
    /// Frames in a row that continued a cut layout. Only meaningful while `frames_unpublished`.
    continued_frames: u8,
    /// What the keyboard was told about the focus. Never borrowed while user code runs.
    ime: RefCell<ImeState>,
    reveal: RefCell<RevealState>,
    /// Whether the last input was a key the app took. The focused element shows its focus ring
    /// then.
    key_mode: Cell<bool>,
    /// A focus move put off by a page, finished after the next paint.
    pending_step: Cell<Option<PendingStep>>,
    a11y_ids: A11yIds,
    toolkit_name: &'static str,
    /// Each text input's runs from the last accessibility tree, which a service's text positions
    /// name.
    a11y_texts: FxHashMap<ElementId, BuiltText>,
    /// Each text input's value and runs from the last accessibility tree, reused while unchanged.
    a11y_cache: RefCell<FxHashMap<ElementId, CachedText>>,
    a11y_mask_revealed: bool,
    reveal_again: Rc<RevealAgain>,
    announcer: Rc<Announcer>,
    warnings: Rc<Warnings>,
    /// An emptied scene for the next frame to fill (see [`App::recycle_scene`]).
    spare_scene: Option<Scene>,
    /// The instances of each kind the last frame drew.
    last_drawn: [usize; INSTANCE_KINDS],
    wipe_asked: Rc<WipeAsked>,
    /// Whether a renderer purge waits (see [`App::take_purge_request`]).
    purge_asked: bool,
    /// Whether a wipe ran and no frame has been painted since. A scene the renderer gives back is
    /// then overwritten.
    wiped_since_paint: bool,
    scroll: ScrollRouting,
    hover: HoverState,
    buttons: PointerButtons,
    images: crate::image::cache::ImageCache,
    field_key_rules: FieldKeyRules,
    /// The host's last [`App::set_active`].
    active: bool,
    /// See [`App::set_first_draws_bounded`].
    first_draws_bounded: bool,
    autofill_lists: autofill::Lists,
    capture: Capture,
}

/// A waiting [`reveal_focus_again`] request.
#[derive(Default)]
struct RevealAgain(Cell<bool>);

/// Reveals the focused element again after the next paint, as if the focus had just moved to it. A
/// frame is wanted for it.
///
/// For a scroller that refused a reveal while the user dragged it: it asks for one at the release.
/// Does nothing without a focused element inside an [`on_reveal`](BuildCx::on_reveal) element.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn reveal_focus_again() {
    extension::<RevealAgain>().0.set(true);
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Routed {
    Unhandled,
    /// A field took it as an edit or a caret move. Key mode stays as it was.
    Edited,
    /// It moved the focus, paged or clicked. Key mode switches on.
    Moved,
}

impl Routed {
    fn moved(moved: bool) -> Routed {
        if moved {
            Routed::Moved
        } else {
            Routed::Unhandled
        }
    }
}

#[derive(Clone, Copy)]
struct Move {
    forward: bool,
    /// The axis an arrow moves along, `None` for Tab. Only a scroller along it pages.
    axis: Option<Axis>,
    /// Only text inputs count, for a soft keyboard's Tab.
    inputs_only: bool,
}

/// A focus move that waits for the paint after a page.
#[derive(Clone, Copy)]
struct PendingStep {
    scroller: ElementId,
    /// The focus when it paged.
    from: Option<ElementId>,
    forward: bool,
    inputs_only: bool,
}

/// What the last reveal check saw.
#[derive(Default)]
struct RevealState {
    /// The focused element.
    field: Option<ElementId>,
    /// Its nearest `on_reveal` ancestor, and that ancestor's length along its axis in dp.
    target: Option<ElementId>,
    length: f32,
    /// The revision and selection of a field's buffer.
    seen: Option<(u64, Range<usize>)>,
    /// Set when the last reveal had to use a culled editor's whole box, to ask again after the next
    /// paint. Holds `target`'s transform after that reveal, to tell whether something else moved
    /// it.
    retry: Option<Transform>,
}

/// A reveal to ask for, in `target`'s local dp along its axis.
struct RevealRequest {
    target: ElementId,
    length: f32,
    top: f32,
    bottom: f32,
    /// False when the caret is unknown because the editor is culled.
    painted: bool,
    transform: Transform,
}

/// Keeps [`Env::dark`] at the app's choice, or else the system's setting.
fn follow_theme(env: Env) {
    keep_effective(env.dark, env.system_dark, env.dark_override);
}

/// Keeps [`Env::reduce_motion`] at the app's choice, or else the system's setting.
fn follow_reduce_motion(env: Env) {
    keep_effective(
        env.reduce_motion,
        env.system_reduce_motion,
        env.reduce_motion_override,
    );
}

/// Keeps `effective` at `chosen.unwrap_or(system)` once either input has left its start value.
/// Until then a direct write of `effective` stands. After that it is undone in the same flush.
fn keep_effective(effective: Signal<bool>, system: Signal<bool>, chosen: Signal<Option<bool>>) {
    let engaged = Cell::new(false);
    effect(move || {
        let chosen = chosen.get();
        let system = system.get();
        let now = effective.get();
        if !engaged.get() {
            if chosen.is_none() && !system {
                return;
            }
            engaged.set(true);
        }
        let want = chosen.unwrap_or(system);
        if now != want {
            effective.set(want);
        }
    });
}

impl App {
    /// Builds the app from the view `root` returns. `root` and the view's build run in a scope of
    /// their own, which lives as long as the app.
    pub fn new<V: View>(text: TextPainter, root: impl FnOnce() -> V) -> App {
        App::with_host_values(text, HostValues::new(), root)
    }

    fn build_with_values<V: View>(
        text: TextPainter,
        values: HostValues,
        root: impl FnOnce() -> V,
    ) -> App {
        let rt = Runtime::new();
        // First, so that the view's build can make calls. The bridge records this thread as the UI
        // thread.
        let plugins = rt.enter(plugin_ui);
        rt.enter(|| crate::host_values::store(values));
        let tree = Rc::new(RefCell::new(Tree::new()));
        let (env_scope, env, root_id) = rt.enter(|| build_env_and_root(&tree, root));
        {
            let mut t = tree.borrow_mut();
            t.root = t.elements.contains(root_id).then_some(root_id);
        }
        let clock = rt.enter(clock);
        // Made now, since its first read may be in a canvas's paint callback, which must not create
        // a signal.
        rt.enter(frame_time);
        let outbox = rt.enter(outbox);
        let ui_inbox = rt.enter(ui_inbox);
        let flings = rt.enter(host_flings);
        let reveal_again = rt.enter(extension::<RevealAgain>);
        let announcer = rt.enter(announcer);
        let warnings = rt.enter(warnings);
        // Made now, so that a handler's request does not allocate.
        let wipe_asked = rt.enter(extension::<WipeAsked>);
        // Decoded pictures wake the host through the inbox.
        let images =
            crate::image::cache::ImageCache::new(std::sync::Arc::downgrade(&ui_inbox.shared));
        let mut app = App {
            clock,
            outbox,
            flings,
            plugins,
            ui_inbox,
            rt,
            tree,
            text,
            env,
            viewport: (0, 0),
            gesture: Arena::default(),
            gesture_actions: Vec::new(),
            gesture_timers: Vec::new(),
            gesture_fired: Rc::default(),
            hits: Vec::new(),
            spare_hits: Vec::new(),
            ticker_calls: Cell::new(Vec::new()),
            edit_geometry: Cell::new(Vec::new()),
            walk: paint::Walk::default(),
            placements: FxHashMap::default(),
            down_placements: FxHashMap::default(),
            _env_scope: env_scope,
            capped: Cell::new(false),
            frames_unpublished: false,
            continued_frames: 0,
            ime: RefCell::default(),
            reveal: RefCell::default(),
            key_mode: Cell::new(false),
            pending_step: Cell::new(None),
            a11y_ids: A11yIds::default(),
            toolkit_name: accessibility::DEFAULT_TOOLKIT,
            a11y_texts: FxHashMap::default(),
            a11y_cache: RefCell::default(),
            a11y_mask_revealed: false,
            reveal_again,
            announcer,
            warnings,
            spare_scene: None,
            last_drawn: [0; INSTANCE_KINDS],
            wipe_asked,
            purge_asked: false,
            wiped_since_paint: false,
            scroll: ScrollRouting::default(),
            hover: HoverState::default(),
            buttons: PointerButtons::default(),
            images,
            field_key_rules: FieldKeyRules::new(),
            active: true,
            first_draws_bounded: false,
            autofill_lists: autofill::Lists::default(),
            capture: Capture::default(),
        };
        app.flush();
        // After the view's build, which may have read the user's setting.
        let start = app.rt.enter(crate::host_values::start_capture_hiding);
        app.capture = Capture::new(start, app.chosen_hiding());
        app
    }

    /// Runs the queued effects, then updates the keyboard and the focus ring. Raises an effect's
    /// panic after the others ran.
    fn flush(&self) {
        let env = self.env;
        let dark = self.rt.enter(|| env.dark.get_untracked());
        self.flush_from(dark);
    }

    /// Flushes after user code that ran in `catch_unwind`. Returns `ran`'s value or raises the
    /// first panic, `ran`'s before the flush's.
    fn flush_then_finish<R>(&self, ran: std::thread::Result<R>) -> R {
        let flushed = catch_unwind(AssertUnwindSafe(|| self.flush()));
        let (value, ()) = both(ran, flushed).unwrap_or_else(|panic| resume_unwind(panic));
        value
    }

    /// Flushes, and repaints when [`Env::dark`] ends up other than `dark_before`: the default clear
    /// colour follows it even when no binding reads it.
    fn flush_from(&self, dark_before: bool) {
        // Caught, so that a `dark` change in the same flush still repaints.
        let flushed = catch_unwind(AssertUnwindSafe(|| self.flush_rounds()));
        let env = self.env;
        if self.rt.enter(|| env.dark.get_untracked()) != dark_before {
            self.tree.borrow_mut().paint_dirty = true;
        }
        if let Err(panic) = flushed {
            resume_unwind(panic);
        }
    }

    fn flush_rounds(&self) {
        let (mut round, mut tries) = (0, 0);
        loop {
            if self.rt.flush().capped {
                self.capped.set(true);
            }
            if round == FOCUS_ROUNDS {
                break;
            }
            match self.sync_input() {
                Synced::Nothing => break,
                // The fallback of a request may ask again.
                Synced::FellBack if tries < MAX_FOCUS_TRIES => tries += 1,
                Synced::FellBack | Synced::Wrote => round += 1,
            }
        }
        self.sync_cut();
        self.sync_ring();
    }

    /// Points the focus ring at the focused element while in key mode, if its
    /// [semantics](crate::Semantics::focus_ring) want one and it is not disabled.
    fn sync_ring(&self) {
        let env = self.env;
        let (focus, dark) = self
            .rt
            .enter(|| (env.focus.get_untracked(), env.dark.get_untracked()));
        let mut tree = self.tree.borrow_mut();
        let ring = focus.filter(|_| self.key_mode.get()).and_then(|e| {
            let el = tree.elements.get(e)?;
            let wanted =
                el.semantics.as_ref().is_none_or(|s| s.focus_ring) && !accessibility::disabled(el);
            let color = el.visual.focus_ring.unwrap_or(if dark {
                DEFAULT_RING_DARK
            } else {
                DEFAULT_RING_LIGHT
            });
            wanted.then_some((e, color))
        });
        if tree.ring != ring {
            tree.ring = ring;
            tree.paint_dirty = true;
        }
    }

    /// Runs `f` inside the app's runtime, then runs the effects it woke. A host or a test uses it
    /// to push values into signals. Call [`App::frame`] afterwards.
    ///
    /// # Panics
    ///
    /// When `f` or an effect panics.
    pub fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.run_then_wipe(|app| {
            let r = app.rt.enter(f);
            app.flush();
            r
        })
    }

    /// `e`'s box from the last layout, in dp relative to its parent's border box. All zeros before
    /// the first frame, and `None` once `e` was removed.
    pub fn layout_of(&self, e: ElementId) -> Option<LayoutFrame> {
        let tree = self.tree.borrow();
        tree.elements.get(e).map(|el| tree.layout.frame(el.node))
    }

    /// Handles one pointer event in physical px. Returns whether a frame is wanted.
    ///
    /// Only the first pointer counts. Others are ignored until it lifts. A `Down` hits the topmost
    /// painted element under it, unless that one [passes input
    /// through](BuildCx::bind_pass_through). An element without handlers still blocks the ones
    /// below it, and opacity does not matter. The recognizers of the hit element and its ancestors
    /// compete for the gesture (see [`BuildCx::on_pan`], [`BuildCx::on_long_press`] and
    /// [`BuildCx::set_scrollable`]), and the nearest one with a tap or press handler is pressed.
    ///
    /// An `Up` within 8 dp of the `Down` taps. Moving further, a `Cancel`, a pan that claims the
    /// drag, or a long press releases the press without a tap. A touch that an
    /// [`on_down`](BuildCx::on_down) swallowed presses nothing. An element removed during its
    /// gesture drops out without a call.
    ///
    /// Handlers get positions in the element's local dp: a tap or a long press from where the
    /// element was painted at the `Down`, a pan from where it was painted last.
    ///
    /// Timers set by the handlers count from the event's time if that is plausible (from 10 s
    /// before to a day after the latest time the app knows), and from the next frame otherwise.
    ///
    /// If a handler panics, the other calls of the event and the effects still run, then the first
    /// panic is raised again. The handler is kept.
    ///
    /// A `Cancel` ends the gesture of the pointer with its id. Hosts must send
    /// [`PointerEvent::cancel`], which ends any gesture, when the app pauses, loses focus or loses
    /// its surface, and when the platform cancels the touch stream. Without it a press stays
    /// pressed.
    ///
    /// A resting finger wants no frames. For a press in a scrollable that waits to show,
    /// [`App::next_deadline_ns`] reports when to wake.
    ///
    /// A `Down` hides the focus ring and keeps the focus.
    ///
    /// **Buttons.** All of the above holds for [`PointerButton::Primary`], which a finger and a pen
    /// also use. The other buttons do not start a gesture or change the focus:
    ///
    /// - a **secondary** press is written to [`Env::press`], and its release on the same element
    ///   runs the element's [`on_secondary_click_at`](BuildCx::on_secondary_click_at),
    /// - a **back** button's release calls [`App::back`] with [`BackEvent::Invoked`] when
    ///   [`App::can_go_back`] is true,
    /// - a **middle** or a **forward** button does nothing.
    ///
    /// One press counts at a time. Other buttons do nothing while a primary gesture runs, and a
    /// primary press cancels the press of another button.
    ///
    /// [`PointerButton::Primary`]: crate::PointerButton::Primary
    pub fn pointer(&mut self, e: PointerEvent) -> bool {
        let trusted = self.clock.trusts_event_time(e.time_ns);
        self.clock.note_event_time(e.time_ns);
        self.pending_step.set(None);
        if let Some(wanted) = self.other_button(&e, trusted) {
            return wanted;
        }
        self.hover.note_pointer(&e);
        if e.phase == PointerPhase::Down {
            self.key_mode.set(false);
        }
        let _at = trusted.then(|| self.clock.dispatch_at(e.time_ns));
        let (swallowers, pressed, down_panic) = self.touch_down(e);
        if let Some(pressed) = pressed {
            self.note_press(pressed);
        }
        let mut placements = None;
        // Taken out so that `run_gesture` can borrow `self`. Put back empty, for its room.
        let mut actions = std::mem::take(&mut self.gesture_actions);
        {
            let tree = self.tree.borrow();
            self.gesture.forget_dead(|id| tree.elements.contains(id));
            let scale = tree.scale;
            let (hits, painted) = (&self.hits, &self.placements);
            self.gesture
                .handle(e, scale, SLOP_DP * scale, &mut actions, |x, y| {
                    let path = hit_path(hits, &tree, x / scale, y / scale);
                    placements = Some(path_placements(painted, &path));
                    let mut p = participants(&tree, &path);
                    if !swallowers.is_empty() {
                        p.press = None;
                        p.long_press = None;
                    }
                    p.swallowers = swallowers;
                    p
                });
        }
        if let Some(placements) = placements {
            self.down_placements = placements;
        }
        // The arena's calls run even after an `on_down` panic.
        let gestured = catch_unwind(AssertUnwindSafe(|| self.run_gesture(&mut actions)));
        self.gesture_actions = actions;
        let mut first = down_panic;
        if let Err(p) = gestured {
            keep_first_panic(&mut first, p);
        }
        self.finish_then_wipe(first.map_or(Ok(()), Err));
        self.wants_frame()
    }

    /// Writes `pressed` to [`Env::press`], an equal value too, so a binding sees each press.
    fn note_press(&self, pressed: Option<ElementId>) {
        let press = self.env.press;
        self.rt.enter(|| press.set(pressed));
    }

    /// For a `Down` the arena takes, calls the [`on_down`](BuildCx::on_down) handlers on the hit
    /// path, innermost first.
    ///
    /// Returns the elements that swallowed the touch, the new value of [`Env::press`] (the outer
    /// `None` when the arena does not take the event), and the first panic. A handler that panics
    /// swallows nothing.
    fn touch_down(
        &mut self,
        e: PointerEvent,
    ) -> (Vec<ElementId>, Option<Option<ElementId>>, DownPanic) {
        if e.phase != PointerPhase::Down
            || !(e.x.is_finite() && e.y.is_finite())
            || !self.gesture.accepts_down(e.id)
        {
            return (Vec::new(), None, None);
        }
        self.note_input(e.kind != PointerKind::Mouse);
        let (mut targets, pressed): (Vec<ElementId>, Option<ElementId>) = {
            let tree = self.tree.borrow();
            let s = tree.scale;
            let path = hit_path(&self.hits, &tree, e.x / s, e.y / s);
            // What a press would go to, or else the innermost element hit.
            let pressed = participants(&tree, &path).press.or(path.first().copied());
            let targets = path
                .into_iter()
                .filter(|&id| {
                    tree.elements
                        .get(id)
                        .is_some_and(|el| el.rare.on_down.is_some())
                })
                .collect();
            (targets, pressed)
        };
        let mut panic = None;
        // The handlers' list becomes the swallowers' list, to save an allocation per `Down`.
        targets.retain(|&t| {
            let ran = catch_unwind(AssertUnwindSafe(|| {
                let mut took = false;
                self.call(t, down_slot, |h| took = h(DownCall::Down));
                took
            }));
            ran.unwrap_or_else(|p| {
                keep_first_panic(&mut panic, p);
                false
            })
        });
        // An empty list is freed here instead of living as long as the gesture.
        let swallowers = if targets.is_empty() {
            Vec::new()
        } else {
            targets
        };
        (swallowers, Some(pressed), panic)
    }

    /// Hands the arena timers that fired in this frame's tick to the arena. A handler's panic is
    /// raised after the last timer.
    fn gesture_timers_fired(&mut self) {
        let fired = std::mem::take(&mut *self.gesture_fired.borrow_mut());
        let mut panic = None;
        for (kind, serial) in fired {
            let ran = catch_unwind(AssertUnwindSafe(|| {
                let mut actions = {
                    let tree = self.tree.borrow();
                    self.gesture.forget_dead(|id| tree.elements.contains(id));
                    self.gesture.timer(kind, serial)
                };
                self.run_gesture(&mut actions);
            }));
            if let Err(p) = ran {
                keep_first_panic(&mut panic, p);
            }
        }
        if let Some(p) = panic {
            resume_unwind(p);
        }
    }

    /// Runs the arena's actions in order. The arena has already moved on, so every action runs even
    /// if one panics, and the first panic is raised at the end. Leaves `actions` empty.
    fn run_gesture(&mut self, actions: &mut Vec<Action>) {
        let mut panic = None;
        for action in actions.drain(..) {
            let ran = catch_unwind(AssertUnwindSafe(|| self.run_action(action)));
            if let Err(p) = ran {
                keep_first_panic(&mut panic, p);
            }
        }
        if let Some(p) = panic {
            resume_unwind(p);
        }
    }

    fn run_action(&mut self, action: Action) {
        if gated_target(&action).is_some_and(|t| !self.activation_open(t)) {
            return;
        }
        match action {
            Action::Press(t, down) => self.call(t, press_slot, |h| h(down)),
            Action::Tap(t, at) => {
                let Some((x, y)) = self.local_at_down(t, at) else {
                    return;
                };
                self.call_both(t, tap_slot, tap_at_slot, |h| h(), |h| h(x, y));
            }
            Action::DoubleTap(t, at) => {
                let Some((x, y)) = self.local_at_down(t, at) else {
                    return;
                };
                self.call(t, double_tap_slot, |h| h(x, y));
            }
            Action::LongPress(t, at) => {
                let Some((x, y)) = self.local_at_down(t, at) else {
                    return;
                };
                self.call_both(t, long_press_slot, long_press_at_slot, |h| h(), |h| h(x, y));
            }
            Action::Pan(t, event) => {
                let Some(event) = self.local_pan(t, event) else {
                    return;
                };
                self.call(t, pan_slot, |h| h(event));
            }
            Action::LongPressDrag(t, event) => {
                let Some(event) = self.local_pan(t, event) else {
                    return;
                };
                self.call(t, long_press_drag_slot, |h| h(event));
            }
            Action::DownEnd(t) => self.call(t, down_slot, |h| {
                h(DownCall::End);
            }),
            Action::StartTimer {
                kind,
                gesture,
                delay_ms,
            } => {
                let fired = Rc::clone(&self.gesture_fired);
                let fire = move || fired.borrow_mut().push((kind, gesture));
                // Without a frame lead, so a finger held still causes no frame before the press
                // shows.
                let timer = self.rt.enter(|| match kind {
                    TimerKind::PressDelay => after_without_lead(delay_ms, fire),
                    TimerKind::LongPress => after(delay_ms, fire),
                });
                self.gesture_timers.push(timer);
            }
            Action::CancelTimers => {
                let timers = std::mem::take(&mut self.gesture_timers);
                self.rt.enter(|| timers.into_iter().for_each(Timer::cancel));
            }
        }
    }

    /// Whether `e`'s activation handlers may run now.
    fn activation_open(&self, e: ElementId) -> bool {
        self.rt.enter(|| activation::activation_open(&self.tree, e))
    }

    /// `at` (absolute dp) in `e`'s local dp, from where `e` was painted at the gesture's `Down`.
    fn local_at_down(&self, e: ElementId, at: (f32, f32)) -> Option<(f32, f32)> {
        let placement = self
            .down_placements
            .get(&e)
            .or_else(|| self.placements.get(&e))
            .copied();
        local(at, placement)
    }

    /// `event` with its position in `e`'s local dp and `e`'s zoom, from where `e` was last painted.
    /// Distances and velocity stay in screen dp.
    fn local_pan(&self, e: ElementId, event: PanEvent) -> Option<PanEvent> {
        let placement = self
            .placements
            .get(&e)
            .or_else(|| self.down_placements.get(&e))
            .copied();
        let (x, y) = local((event.x, event.y), placement)?;
        Some(PanEvent {
            x,
            y,
            zoom: placement?.zoom,
            ..event
        })
    }

    /// Calls `e`'s handlers in `first` and `second`. The second runs even if the first panics. Then
    /// the first panic is raised.
    fn call_both<A, B>(
        &self,
        e: ElementId,
        first: fn(&mut Element) -> Option<&mut Option<A>>,
        second: fn(&mut Element) -> Option<&mut Option<B>>,
        run_first: impl FnOnce(&mut A),
        run_second: impl FnOnce(&mut B),
    ) {
        let first = catch_unwind(AssertUnwindSafe(|| self.call(e, first, run_first)));
        let second = catch_unwind(AssertUnwindSafe(|| self.call(e, second, run_second)));
        if let Err(panic) = both(first, second) {
            resume_unwind(panic);
        }
    }

    fn call<H>(
        &self,
        e: ElementId,
        slot: fn(&mut Element) -> Option<&mut Option<H>>,
        run: impl FnOnce(&mut H),
    ) {
        self.call_at(e, &slot, run);
    }

    /// [`App::call`] for a slot `e` may not have. Returns whether a handler ran.
    fn call_at<H>(
        &self,
        e: ElementId,
        slot: &dyn Fn(&mut Element) -> Option<&mut Option<H>>,
        run: impl FnOnce(&mut H),
    ) -> bool {
        self.rt.enter(|| {
            let handler = self
                .tree
                .borrow_mut()
                .elements
                .get_mut(e)
                .and_then(|el| slot(el)?.take());
            let mut lent = Lent {
                tree: &self.tree,
                id: e,
                slot,
                handler,
            };
            let Some(h) = lent.handler.as_mut() else {
                return false;
            };
            run(h);
            true
        })
    }

    /// Passes a back event to the active back handler, the one registered last on a live element
    /// ([`BuildCx::on_back`]). Returns what the handler returns, or false when there is none and
    /// the platform should act.
    ///
    /// A `Progress` fraction is clamped to 0..=1, and a NaN one is dropped. The effects the handler
    /// wakes run before this returns. Call [`App::frame`] afterwards.
    ///
    /// # Panics
    ///
    /// When the handler or an effect panics. The handler is kept.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn back(&mut self, e: BackEvent) -> bool {
        let e = match e {
            BackEvent::Progress { fraction } if fraction.is_nan() => return false,
            BackEvent::Progress { fraction } => BackEvent::Progress {
                fraction: fraction.clamp(0.0, 1.0),
            },
            other => other,
        };
        self.pending_step.set(None);
        let Some(target) = self.tree.borrow_mut().back_target() else {
            return false;
        };
        self.run_then_wipe(|app| {
            let mut handled = false;
            app.call(target, back_slot, |h| handled = h(e));
            app.flush();
            handled
        })
    }

    /// Whether a back event would be handled now, by the active back handler's `enabled` signal.
    /// The host reads it after every call that may have changed it, to decide whether back events
    /// come to the app at all.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn can_go_back(&self) -> bool {
        let enabled = {
            let mut tree = self.tree.borrow_mut();
            tree.back_target()
                .and_then(|t| tree.elements.get(t))
                .and_then(|el| el.rare.back_enabled)
        };
        enabled.is_some_and(|s| self.rt.enter(|| s.try_get_untracked() == Some(true)))
    }

    fn gesture_active(&self) -> bool {
        let tree = self.tree.borrow();
        self.gesture.active(|id| tree.elements.contains(id))
    }

    fn wants_frame(&self) -> bool {
        self.frames_unpublished || self.wants_frame_otherwise()
    }

    /// Whether a frame is wanted for more than continuing a layout that was cut off.
    fn wants_frame_otherwise(&self) -> bool {
        let dirty = {
            let tree = self.tree.borrow();
            tree.layout_dirty || tree.paint_dirty
        };
        dirty
            || self.reveal_due()
            || self.gesture_active()
            || self.clock.wants_frame()
            || self.wipe_waits()
            || self.capture_choice_waits()
            || self.images.wants_frame()
            || self.text.owes_glyphs()
    }

    /// Whether a reveal check is due. It runs after a paint, so a frame is wanted for it.
    fn reveal_due(&self) -> bool {
        let focus = self.env.focus;
        let Some(focus) = self.rt.enter(|| focus.get_untracked()) else {
            return false;
        };
        if self.reveal_again.0.get() || self.reveal.borrow().retry.is_some() {
            return true;
        }
        if self.reveal.borrow().field == Some(focus) {
            return false;
        }
        let tree = self.tree.borrow();
        let mut cur = tree.elements.get(focus).and_then(|el| el.parent);
        // `Tree::set_children` refuses cycles. The bound is a second guard.
        for _ in 0..tree.elements.len() {
            let Some(el) = cur.and_then(|id| tree.elements.get(id)) else {
                break;
            };
            if el.rare.on_reveal.is_some() {
                return true;
            }
            cur = el.parent;
        }
        false
    }

    /// The earliest time the app needs a frame, in ns on the frame clock: that of an [`after`]
    /// timer or a [sleeping](crate::Ticker::sleep) ticker. The host schedules a frame for it, and
    /// asks again if it drew one earlier.
    ///
    /// A timer due within a frame already makes a frame wanted. A timer or sleep set outside a
    /// frame or an event is due at once, since it counts from the next frame.
    pub fn next_deadline_ns(&self) -> Option<i64> {
        self.clock.next_deadline_ns()
    }

    /// Whether a [sleeping](crate::Ticker::sleep) ticker is due at `now_ns` on the frame clock. The
    /// frame at `now_ns` then draws anyway, so a host may add work to it. Timers do not count: one
    /// that is due may change nothing.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ticker_wake_due(&self, now_ns: i64) -> bool {
        self.clock
            .next_ticker_wake_ns()
            .is_some_and(|wake| wake <= now_ns)
    }

    /// Runs what is due, lays out what changed and paints. Returns `None` when there is nothing to
    /// draw.
    ///
    /// `now_ns` is the frame time on the host's monotonic clock, normally the display's vsync time.
    /// If it went back or jumped more than 10 s ahead, animations do not advance in this frame.
    ///
    /// In order: [`frame_time`](crate::frame_time) is written, waiting plugin work is delivered
    /// ([`App::deliver_plugin`]), due timers fire (earliest first), animations step,
    /// [tickers](crate::ticker) run, then effects. A requested [`wipe_sensitive`] is done before
    /// the layout.
    ///
    /// After the layout, the [frame signals](BuildCx::frame_signal) that moved are written and
    /// their effects run. If those change the layout, it is repeated for up to 3 rounds (see
    /// [`FrameOutput::effects_capped`]).
    ///
    /// After the paint, changed editor [geometry](crate::Editable::geometry) is written, and the
    /// focused element is revealed if needed ([`BuildCx::on_reveal`]). What that changes shows in
    /// the next frame.
    ///
    /// # Panics
    ///
    /// When user code that the frame runs panics. The frame's other timers, tickers and effects
    /// still run, then the first panic is raised again. That frame is not drawn. A ticker that
    /// panicked stops. The host should ask for another frame, which draws as usual.
    ///
    /// Elements nested more than 256 levels deep are left out of the layout, with a `LayoutTooDeep`
    /// warning ([`App::take_warnings`]).
    pub fn frame(&mut self, now_ns: i64) -> Option<FrameOutput> {
        self.clock.begin_frame(now_ns);
        // Before the tickers: one that follows a fling the watchdog drops sees it in this frame.
        self.flings.begin_frame(now_ns, &self.outbox);
        // Before the frame time is written, which changes in every frame.
        let only_continues = self.only_continues_layout();
        let _at = self.clock.dispatch_at(now_ns);
        // The wipe comes before the layout, so a timer's lock lays out the lock screen from a
        // cleared atlas in this frame.
        let ticked = self.run_then_wipe(|app| app.deliver_and_tick(now_ns));
        // A ticker that ran and goes on draws this frame even when it now sleeps.
        if !ticked && !self.wants_frame() {
            return None;
        }
        self.gesture.drew();
        self.layout_and_publish(only_continues);
        // Before the paint, so that this frame draws the pictures decoded since the last one.
        self.images.begin_frame(&self.warnings);
        let env = self.env;
        let dark = self.rt.enter(|| env.dark.get_untracked());
        let mut tree = self.tree.borrow_mut();
        // Needed by the paint, which leaves out backgrounds of this colour with nothing under them.
        let clear = paint::clear_color(&tree, default_clear(dark));
        let text_is_new = std::mem::take(&mut tree.text_renewed);
        self.text
            .begin_frame(match (self.first_draws_bounded, text_is_new) {
                (false, _) => FirstDraws::All,
                (true, true) => FirstDraws::Window,
                (true, false) => FirstDraws::Frame,
            });
        let generation = self.text.atlas_generation();
        let mut scene = self.spare_scene.take().unwrap_or_default();
        let s = tree.scale;
        let surface = (self.viewport.0 as f32 / s, self.viewport.1 as f32 / s);
        // In the runtime: a canvas's paint callback reads signals.
        let text = &mut self.text;
        let (images, warnings) = (&mut self.images, &self.warnings);
        let (walk, hits) = (&mut self.walk, &mut self.spare_hits);
        self.rt.enter(|| {
            let painters = paint::Painters {
                text: &mut *text,
                images: &mut *images,
                warnings,
            };
            paint::paint(&mut tree, painters, &mut scene, surface, clear, walk, hits);
        });
        if text.atlas_generation() != generation {
            // `Scene::clear` forgets the clear colour, and the walk sets it again.
            // `Scene::clear` forgot the clear colour; the walk tells the scene again.
            scene.clear();
            self.rt.enter(|| {
                let painters = paint::Painters {
                    text: &mut *text,
                    images: &mut *images,
                    warnings,
                };
                paint::paint(&mut tree, painters, &mut scene, surface, clear, walk, hits);
            });
        }
        tree.paint_dirty = false;
        let hides_secrets = tree.hide_secrets;
        let wiped = std::mem::take(&mut self.wiped_since_paint);
        drop(tree);
        self.placements.clear();
        std::mem::swap(&mut self.hits, &mut self.spare_hits);
        self.placements
            .extend(self.hits.iter().map(|h| (h.id, h.placement())));
        self.capture.painted();
        self.after_paint(wiped);
        self.last_drawn = scene.instance_counts();
        self.walk.handed_over();
        Some(FrameOutput {
            scene,
            clear,
            wants_next: self.wants_frame(),
            effects_capped: self.capped.replace(false),
            hides_secrets,
        })
    }

    /// Builds the accessibility tree from the last paint: a window root with the viewport scale,
    /// and below it every painted element that is neither [hidden](crate::Semantics::hidden) nor
    /// fully transparent, nor inside such an element. `focus` is the [focused](Env::focus)
    /// element's node, or the root.
    ///
    /// A text input takes its role from its [`InputKind`] and its value and selection from its
    /// buffer, with one text run per painted line. A masked secret is a password input with one `•`
    /// per grapheme, never its text. A revealed one is a plain text input with its text (see
    /// [`App::mask_revealed_secrets`]).
    ///
    /// A node id stays with its element and is never reused. A text input that turns masked gets
    /// new ids, because a service would otherwise be told of the change together with the old text.
    ///
    /// The [announcements](crate::announce) made since the last build become live labels under the
    /// root. Each stays for about a second, then the next build leaves it out and its text is
    /// wiped.
    ///
    /// A build walks all painted elements, so build only when the platform asks or
    /// [`App::take_accessibility_change`] says so.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn accessibility_tree(&mut self) -> accesskit::TreeUpdate {
        let focus = self.env.focus;
        let focus = self.rt.enter(|| focus.get_untracked());
        let fields = self.a11y_fields();
        let mut update = accessibility::build(
            &self.tree.borrow(),
            &self.hits,
            &mut self.a11y_ids,
            self.viewport,
            focus,
            &fields,
            self.toolkit_name,
        );
        let (announcer, ids, scope) = (&self.announcer, &mut self.a11y_ids, self._env_scope);
        let gone = self.rt.enter(|| announcer.hand_over(scope, || ids.fresh()));
        self.announcer
            .with_shown(|shown| accessibility::add_announcements(&mut update, shown));
        drop(gone);
        self.a11y_texts = fields
            .into_iter()
            .map(|(e, f)| (e, f.into_built()))
            .collect();
        update
    }

    /// Tells the app whether an accessibility service is active. Off by default. While it is off,
    /// [`announce`](crate::announce) keeps nothing. Turning it off wipes the announcements waiting
    /// or shown.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_accessibility_active(&mut self, active: bool) {
        let announcer = &self.announcer;
        self.rt.enter(|| announcer.set_active(active));
    }

    /// The number of [announcements](crate::announce) that wait for the next tree build.
    pub(crate) fn pending_announcements(&self) -> usize {
        self.announcer.pending_len()
    }

    /// Drops and wipes every announcement, waiting or shown. A shown one's node leaves the tree
    /// with the next build.
    fn drop_announcements(&mut self) {
        let announcer = &self.announcer;
        if self.rt.enter(|| announcer.clear()) {
            self.tree.borrow_mut().a11y_dirty = true;
        }
    }

    /// What each painted text input with a live buffer shows accessibility services.
    fn a11y_fields(&self) -> FxHashMap<ElementId, FieldText> {
        let mut painted: FxHashMap<ElementId, Hit> =
            FxHashMap::with_capacity_and_hasher(self.hits.len(), FxBuildHasher::default());
        let mut inputs: Vec<(ElementId, TextInputSlot)> = Vec::new();
        for hit in &self.hits {
            if let Entry::Vacant(slot) = painted.entry(hit.id) {
                slot.insert(*hit);
                inputs.extend(self.input_of(hit.id).map(|input| (hit.id, input)));
            }
        }
        let mut fields =
            FxHashMap::with_capacity_and_hasher(inputs.len(), FxBuildHasher::default());
        let mut kept = FxHashMap::with_capacity_and_hasher(inputs.len(), FxBuildHasher::default());
        for (id, input) in inputs {
            let config = self.config_of(&input);
            let (kind, read_only) = (self.a11y_kind(config.kind), config.read_only);
            let editor = input.editable.id();
            let editor_hit = painted.get(&editor).copied();
            let buffer = input.buffer;
            // Taken out while the config and the buffer, which are user code, run.
            let mut cached = self.a11y_cache.borrow_mut().remove(&id);
            let text = self.rt.enter(|| {
                untrack(|| {
                    // The config may have disposed the buffer.
                    buffer.try_with(|b| {
                        let tree = self.tree.borrow();
                        FieldText::of(&tree, kind, editor, editor_hit, b, &mut cached)
                    })
                })
            });
            if let Some(text) = text.map(|t| t.with_read_only(read_only)) {
                fields.insert(id, text);
                kept.extend(cached.map(|c| (id, c)));
            }
        }
        *self.a11y_cache.borrow_mut() = kept;
        fields
    }

    /// Whether the [accessibility tree](App::accessibility_tree) has changed since the last call
    /// that returned true.
    ///
    /// A change that needs a paint is reported only after it, any other at once. A change that a
    /// service cannot see does not count: colours, borders, radii, a caret blink, or an opacity
    /// other than to or from 0. A transform counts, because it moves the boxes a service reads.
    ///
    /// Also resets [`App::accessibility_urgency`].
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_accessibility_change(&mut self) -> bool {
        let announcing = self.announcer.has_pending() || self.announcer.has_expired();
        let mut tree = self.tree.borrow_mut();
        let current = !tree.layout_dirty && !tree.paint_dirty;
        // `|`, not `||`: the flag is taken even while announcing.
        let changed = current && (std::mem::take(&mut tree.a11y_dirty) | announcing);
        if changed {
            tree.a11y_urgent = false;
        }
        changed
    }

    /// The change [`App::take_accessibility_change`] would report, and how soon a service must hear
    /// of it, without taking it.
    ///
    /// It is [`Urgent`](AccessibilityChange::Urgent) when the focus moved, a text input's text,
    /// kind or selection changed, a [live](crate::LiveRegion) element's semantics changed, an
    /// [accessibility action](App::accessibility_action) ran, or something was
    /// [announced](crate::announce). Any other change is [`Routine`](AccessibilityChange::Routine).
    /// A platform may hold a routine change back for a while and take it later.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn accessibility_urgency(&self) -> AccessibilityChange {
        let announcing = self.announcer.has_pending();
        let expired = self.announcer.has_expired();
        let tree = self.tree.borrow();
        let current = !tree.layout_dirty && !tree.paint_dirty;
        match (
            current && (tree.a11y_dirty || announcing || expired),
            tree.a11y_urgent || announcing,
        ) {
            (false, _) => AccessibilityChange::None,
            (true, false) => AccessibilityChange::Routine,
            (true, true) => AccessibilityChange::Urgent,
        }
    }

    /// Carries out an accessibility service's action on a node of the last
    /// [tree](App::accessibility_tree). Returns whether something ran. The effects it woke have run
    /// by then. Call [`App::frame`] afterwards.
    ///
    /// - **`Click`** runs the element's [`on_activate`](BuildCx::on_activate). Without one, a text
    ///   input takes the focus, and any other element gets its tap handlers at the middle of its
    ///   painted box. On the button of an [extra action](BuildCx::accessibility_action) it runs
    ///   that action. Sets [`Env::press`] first, as a touch does.
    /// - **`Focus`** moves [`Env::focus`] to a clickable, [adjustable](BuildCx::on_adjust) or text
    ///   input element, or to a scroller that is a focus stop. A text input also shows the
    ///   keyboard, unless it is [read-only](InputConfig::read_only).
    /// - **`ScrollUp`**, **`ScrollLeft`**, **`ScrollDown`** and **`ScrollRight`** page the nearest
    ///   [`on_scroll_page`](BuildCx::on_scroll_page) scroller, the element or an ancestor. True
    ///   only when it moved. The unit must be a page or absent.
    /// - **`Increment`**, **`Decrement`** and **`SetValue`** call the handler of an
    ///   [adjustable](BuildCx::on_adjust) element with a usable [range](crate::Semantics::range).
    ///   The value is clamped into the range. The focus does not move.
    /// - **`Expand`** and **`Collapse`** do what `Click` does on a
    ///   [disclosure](crate::Semantics::expanded) in the other state.
    /// - **`SetTextSelection`** selects in a text input between two positions in the text runs of
    ///   the last tree. A masked secret's bullets map to its graphemes.
    ///
    /// An action that ran hides the focus ring, as a touch does.
    ///
    /// Anything else returns false. That includes an element that was removed, is hidden or
    /// [disabled](crate::Semantics::disabled), or whose [enabled value](BuildCx::bind_enabled)
    /// reads false for a click or an adjustment, a value that is not finite, and a selection whose
    /// text has changed since the tree was built.
    ///
    /// # Panics
    ///
    /// When a handler or an effect panics. The handler is kept.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn accessibility_action(&mut self, req: accesskit::ActionRequest) -> bool {
        self.run_then_wipe(|app| app.run_accessibility_action(req))
    }

    fn run_accessibility_action(&mut self, req: accesskit::ActionRequest) -> bool {
        use accesskit::{Action as A, ActionData, ScrollUnit};
        let Some((e, part)) = self.a11y_target(&req) else {
            return false;
        };
        let page = matches!(
            req.data,
            None | Some(ActionData::ScrollUnit(ScrollUnit::Page))
        );
        self.pending_step.set(None);
        let ran = match (req.action, part, req.data) {
            (A::Click, Part::Element, None) if !self.a11y_focusable(e) => false,
            (A::Focus, Part::Element, None) if !self.a11y_takes_focus(e) => false,
            (A::Click, Part::Element, None) => {
                self.note_press(Some(e));
                self.a11y_click(e)
            }
            (A::Click, Part::Action(n), None) => {
                self.note_press(Some(e));
                let index = usize::try_from(n).unwrap_or(usize::MAX);
                self.call_at(
                    e,
                    &|el| {
                        el.rare
                            .made()?
                            .a11y_actions
                            .get_mut(index)
                            .map(|a| &mut a.run)
                    },
                    |h| h(),
                )
            }
            (A::Focus, Part::Element, None) => {
                self.a11y_focus(e);
                true
            }
            // Refuses a stale request.
            (action @ (A::Expand | A::Collapse), Part::Element, None)
                if self
                    .tree
                    .borrow()
                    .elements
                    .get(e)
                    .and_then(accessibility::expand_action)
                    == Some(action) =>
            {
                self.note_press(Some(e));
                self.a11y_click(e)
            }
            (A::ScrollUp | A::ScrollLeft, Part::Element, _) if page => {
                self.a11y_scroll(e, ScrollStep::Back)
            }
            (A::ScrollDown | A::ScrollRight, Part::Element, _) if page => {
                self.a11y_scroll(e, ScrollStep::Forward)
            }
            (A::SetTextSelection, Part::Element, Some(ActionData::SetTextSelection(s))) => {
                self.a11y_select(e, s)
            }
            (action @ (A::Increment | A::Decrement | A::SetValue), Part::Element, data) => {
                self.a11y_adjust(e, action, data)
            }
            _ => false,
        };
        if ran {
            self.tree.borrow_mut().a11y_urgent = true;
            self.key_mode.set(false);
            self.flush_then_wipe();
        }
        ran
    }

    /// An accessibility click on `e`. Returns false while its [enabled
    /// value](BuildCx::bind_enabled) is false.
    fn a11y_click(&self, e: ElementId) -> bool {
        if !self.activation_open(e) {
            return false;
        }
        if self.call_at(e, &activate_slot, |h| h()) {
            return true;
        }
        let (input, tap) = {
            let tree = self.tree.borrow();
            let Some(el) = tree.elements.get(e) else {
                return false;
            };
            (
                el.rare.text_input.is_some(),
                el.rare.on_tap.is_some() || el.rare.on_tap_at.is_some(),
            )
        };
        // A click has no position for the caret, so it only focuses.
        if input {
            self.a11y_focus(e);
            return true;
        }
        if !tap {
            return false;
        }
        let Some(hit) = self.hits.iter().rev().find(|h| h.id == e).copied() else {
            return false;
        };
        let (x, y) = hit
            .placement()
            .local((hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
        let ran = Cell::new(false);
        self.call_both(
            e,
            tap_slot,
            tap_at_slot,
            |h| {
                ran.set(true);
                h();
            },
            |h| {
                ran.set(true);
                h(x, y);
            },
        );
        ran.get()
    }

    /// Focuses `e`, then flushes. Also shows the keyboard for a text input, in case the user had
    /// closed it.
    fn a11y_focus(&self, e: ElementId) {
        let focus = self.env.focus;
        self.rt.enter(|| focus.set(Some(e)));
        self.flush();
        if self.keyboard_wanted(e) {
            self.outbox.push(PlatformRequest::ShowKeyboard);
        }
    }

    /// Pages the nearest scroller from `e` up. Returns whether it moved, which counts as a press on
    /// the scroller ([`Env::press`]).
    fn a11y_scroll(&self, e: ElementId, step: ScrollStep) -> bool {
        let mut moved = false;
        if let Some(scroller) = self.scroller_of(e, None) {
            self.call(scroller, scroll_page_slot, |h| moved = h(step));
            if moved {
                self.note_press(Some(scroller));
            }
        }
        moved
    }

    /// The nearest [`on_scroll_page`](BuildCx::on_scroll_page) scroller from `e` up, `e` included,
    /// that scrolls along `axis` (any, for `None`). `None` when that one is disabled.
    fn scroller_of(&self, e: ElementId, axis: Option<Axis>) -> Option<ElementId> {
        let tree = self.tree.borrow();
        let mut cur = Some(e);
        let mut steps = 0;
        loop {
            let el = cur.and_then(|id| tree.elements.get(id))?;
            if el.rare.on_scroll_page.is_some()
                && axis.is_none_or(|a| a == accessibility::scroll_axis(el))
            {
                return cur.filter(|_| !accessibility::disabled(el));
            }
            cur = el.parent;
            // `Tree::set_children` refuses cycles. The bound is a second guard.
            steps += 1;
            if steps > tree.elements.len() {
                return None;
            }
        }
    }

    /// Selects in the text input `e` by the runs of the last tree. Returns false when the selection
    /// does not fit them.
    fn a11y_select(&self, e: ElementId, selection: accesskit::TextSelection) -> bool {
        let Some(input) = self.input_of(e) else {
            return false;
        };
        let buffer = input.buffer;
        let revision = self
            .rt
            .enter(|| untrack(|| buffer.with(EditBuffer::revision)));
        let Some((anchor, focus)) = accessibility::selection_bytes(
            &self.a11y_ids,
            &self.a11y_texts,
            e,
            revision,
            selection,
        ) else {
            return false;
        };
        // A byte inside a grapheme rounds down to its start.
        self.rt.enter(|| buffer.update(|b| b.select(anchor, focus)));
        true
    }

    /// The frame's steps before the layout. Returns whether a ticker was called and goes on. A
    /// panic in one step does not stop the others. The first one is raised at the end.
    fn deliver_and_tick(&mut self, now: i64) -> bool {
        let delivered = catch_unwind(AssertUnwindSafe(|| {
            self.deliver_plugin();
        }));
        let ticked = catch_unwind(AssertUnwindSafe(|| self.tick_and_flush(now)));
        let (_, ticked) = both(delivered, ticked).unwrap_or_else(|panic| resume_unwind(panic));
        ticked
    }

    fn tick_and_flush(&mut self, now: i64) -> bool {
        let ticked = self.tick(now);
        let gestured = catch_unwind(AssertUnwindSafe(|| self.gesture_timers_fired()));
        let ran = both(ticked, gestured).map(|(ticked, ())| ticked);
        self.flush_then_finish(ran)
    }

    /// Steps the clock to `now`: the frame-time signal, due timers, animations and tickers.
    /// `Ok(true)` when a ticker was called and goes on, the first panic as `Err` once all ran.
    fn tick(&self, now: i64) -> std::thread::Result<bool> {
        if let Some(s) = self.clock.frame_time_signal() {
            self.rt.enter(|| {
                if s.try_get_untracked().is_some_and(|t| t != now) {
                    // In place: a `set` would box a new value every frame.
                    s.update(|t| *t = now);
                }
            });
        }
        let mut panic = None;
        let mark = self.clock.timer_mark();
        while let Some(timer) = self.clock.take_due(now, mark) {
            let fired = catch_unwind(AssertUnwindSafe(|| self.rt.enter(|| timer.fire())));
            if let Err(p) = fired {
                keep_first_panic(&mut panic, p);
            }
        }
        let writes = self.clock.step(now);
        if !writes.is_empty() {
            self.rt.enter(|| {
                for (s, v) in writes {
                    s.try_set(v);
                }
            });
        }
        match catch_unwind(AssertUnwindSafe(|| self.run_tickers(now))) {
            Ok(ticked) => panic.map_or(Ok(ticked), Err),
            Err(p) => {
                keep_first_panic(&mut panic, p);
                Err(panic.expect("just kept"))
            }
        }
    }

    /// Calls the running [tickers](crate::ticker). One that returns false or panics stops. Returns
    /// whether one goes on. The first panic is raised after the others ran.
    fn run_tickers(&self, now: i64) -> bool {
        let mut calls = self.ticker_calls.take();
        self.clock.ticker_calls(now, &mut calls);
        let mut panic = None;
        let mut kept = false;
        for call in calls.drain(..) {
            let ran = catch_unwind(AssertUnwindSafe(|| self.rt.enter(|| call.call())));
            match ran {
                Ok(true) => kept = true,
                Ok(false) => self.clock.stop_ticker(&call),
                Err(p) => {
                    self.clock.stop_ticker(&call);
                    keep_first_panic(&mut panic, p);
                }
            }
            // `call` may be the last handle on a disposed ticker's closure. It drops here, with no
            // borrow held.
        }
        self.ticker_calls.set(calls);
        if let Some(p) = panic {
            resume_unwind(p);
        }
        kept
    }

    /// Writes the editors' geometry signals that the last paint changed, then flushes.
    fn publish_edit_geometry(&self) {
        let mut pending = self.edit_geometry.take();
        editable::painted_geometry(&mut self.tree.borrow_mut(), &mut pending);
        // No tree borrow is held: `set` only queues effects, which run at the flush.
        let wrote = !pending.is_empty()
            && self.rt.enter(|| {
                let mut wrote = false;
                for &(s, geometry) in &pending {
                    if s.try_with(|g| *g != geometry) == Some(true) {
                        s.set(geometry);
                        wrote = true;
                    }
                }
                wrote
            });
        pending.clear();
        self.edit_geometry.set(pending);
        if wrote {
            self.flush();
        }
    }

    /// After a paint: asks the nearest `on_reveal` ancestor of the focused element to show it, then
    /// flushes. A text input shows its caret when the focus moved to it, its buffer changed or the
    /// ancestor got shorter. Any other element shows its whole box when the focus moved to it or
    /// the ancestor changed.
    ///
    /// Without `ask` it only notes the current state as revealed, for a page that moved away on
    /// purpose.
    fn reveal_focus(&self, ask: bool) {
        let again = self.reveal_again.0.take() && ask;
        let focus = self.env.focus;
        let Some(focused) = self.rt.enter(|| focus.get_untracked()) else {
            *self.reveal.borrow_mut() = RevealState::default();
            return;
        };
        let Some(input) = self.input_of(focused) else {
            self.reveal_box(focused, ask, again);
            return;
        };
        let field = focused;
        let buffer = input.buffer;
        let seen = self
            .rt
            .enter(|| untrack(|| buffer.with(|b| (b.revision(), b.selection()))));
        let below = self.reveal_below_of(focused);
        let editable = input.editable.id();
        let request = reveal_request(&self.tree.borrow(), &self.hits, editable, true, below);
        let mut state = self.reveal.borrow_mut();
        let Some(r) = request else {
            *state = RevealState {
                field: Some(field),
                seen: Some(seen),
                ..RevealState::default()
            };
            return;
        };
        // A retry would undo what else moved the target since (a jump or the user's drag).
        let retry = state
            .retry
            .is_some_and(|t| state.target == Some(r.target) && t == r.transform);
        let due = again
            || retry
            || state.field != Some(field)
            || state.target != Some(r.target)
            || state.seen.as_ref() != Some(&seen)
            || r.length < state.length - FRAME_EPSILON_DP;
        // Retried once only.
        let retry_next = ask && due && !r.painted && state.retry.is_none();
        *state = RevealState {
            field: Some(field),
            target: Some(r.target),
            length: r.length,
            seen: Some(seen),
            retry: None,
        };
        drop(state);
        if ask && due {
            self.call(r.target, reveal_slot, |h| h(r.top, r.bottom));
            self.flush();
            if retry_next {
                self.note_retry(r.target);
            }
        }
    }

    /// The room [`BuildCx::bind_reveal_below`] adds below `field`'s caret. 0 without one, and for a
    /// value that is negative or not finite.
    fn reveal_below_of(&self, field: ElementId) -> f32 {
        let below = {
            let tree = self.tree.borrow();
            tree.elements
                .get(field)
                .and_then(|e| e.rare.reveal_below.clone())
        };
        let Some(below) = below else {
            return 0.0;
        };
        let v = self.rt.enter(|| untrack(|| below()));
        if v.is_finite() { v.max(0.0) } else { 0.0 }
    }

    /// Notes a retry of the reveal just asked of `target`, whose handler has run.
    fn note_retry(&self, target: ElementId) {
        let transform = self.tree.borrow().elements.get(target).map(|e| e.transform);
        let mut state = self.reveal.borrow_mut();
        if state.target == Some(target) {
            state.retry = transform;
        }
    }

    /// [`App::reveal_focus`] for a focused element without a text input. Its whole box is shown
    /// once per move of the focus, so a page that scrolled it away is not undone.
    fn reveal_box(&self, e: ElementId, ask: bool, again: bool) {
        // A pinned element is always in view.
        let pinned = self.tree.borrow().in_pinned(e);
        let request = (!pinned)
            .then(|| reveal_request(&self.tree.borrow(), &self.hits, e, false, 0.0))
            .flatten();
        let mut state = self.reveal.borrow_mut();
        let Some(r) = request else {
            *state = RevealState {
                field: Some(e),
                ..RevealState::default()
            };
            return;
        };
        let due = again
            || state.field != Some(e)
            || state.target != Some(r.target)
            || r.length < state.length - FRAME_EPSILON_DP;
        *state = RevealState {
            field: Some(e),
            target: Some(r.target),
            length: r.length,
            ..RevealState::default()
        };
        drop(state);
        if ask && due {
            self.call(r.target, reveal_slot, |h| h(r.top, r.bottom));
            self.flush();
        }
    }

    /// Repaints everything at the next frame, for a new surface that starts blank. The layout is
    /// kept. The host uploads the glyph atlas for a new GPU texture.
    pub fn repaint_all(&mut self) {
        self.tree.borrow_mut().paint_dirty = true;
    }

    /// Text measurements since the app was made.
    pub(crate) fn measure_calls(&self) -> u64 {
        self.tree.borrow().measure_calls
    }

    /// Layout passes since the app was made.
    pub(crate) fn layout_passes(&self) -> u64 {
        self.tree.borrow().layout_passes
    }

    pub(crate) fn live_elements(&self) -> usize {
        self.tree.borrow().elements.live()
    }

    #[cfg(test)]
    pub(crate) fn back_target_count(&self) -> usize {
        self.tree.borrow().back_targets.len()
    }

    #[cfg(test)]
    pub(crate) fn content_inset_count(&self) -> usize {
        self.tree.borrow().content_inset_count()
    }

    pub(crate) fn layout_nodes(&self) -> usize {
        self.tree.borrow().layout.node_count()
    }

    /// The room, in entries, the frame's working lists keep beyond what they hold.
    #[cfg(test)]
    pub(crate) fn kept_frame_room(&self) -> usize {
        let calls = self.ticker_calls.take();
        let room = calls.capacity();
        self.ticker_calls.set(calls);
        let geometry = self.edit_geometry.take();
        let geometry_room = geometry.capacity();
        self.edit_geometry.set(geometry);
        self.walk.capacity()
            + self.spare_hits.capacity()
            + (self.hits.capacity() - self.hits.len())
            + room
            + geometry_room
    }

    /// Reactive nodes (signals, memos, effects, scopes) alive now.
    pub(crate) fn live_reactive_nodes(&self) -> usize {
        self.rt.live_count()
    }

    /// Applies one keyboard call to the focused field, as Android's `BaseInputConnection` does.
    /// Returns false when no focused field has the keyboard, and wipes the text of a dropped commit
    /// or composition.
    ///
    /// After an edit the keyboard gets a [`PlatformRequest::SelectionChanged`] with the resulting
    /// selection, even if it did not move. Inside `BeginBatch` and `EndBatch`, which nest, the
    /// report waits for the outermost end. `Action` and `Menu` go to the field's `on_action` and
    /// `on_menu`. `Reset`, for a new connection, finishes the composition, closes any open batch
    /// and reports nothing. The effects the edit wakes run before this returns.
    ///
    /// A [read-only](InputConfig::read_only) field refuses `Commit`, `Compose`, `ComposeRegion` and
    /// the deletes. A field that [allows no copy](InputConfig::copy_allowed) refuses a `Menu` of
    /// Copy or Cut.
    ///
    /// A `Commit` and a `Compose` go through the field's [edit filter](crate::EditFilter). If it
    /// changes the text, the keyboard gets a [`PlatformRequest::StartInput`] with `focus_moved`
    /// false instead of the selection report, because its own idea of the text is wrong.
    ///
    /// # Panics
    ///
    /// When a handler, the edit filter or an effect panics. A filter's panic leaves the buffer
    /// unchanged.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_edit(&mut self, edit: ImeEdit) -> bool {
        self.pending_step.set(None);
        let Some((id, input)) = self.keyboard_input() else {
            wipe::wipe_dropped_edit(edit);
            return false;
        };
        if edit.changes_text() && self.is_read_only_input(&input) {
            wipe::wipe_dropped_edit(edit);
            return false;
        }
        if let ImeEdit::Menu(action) = edit
            && self.config_of(&input).refuses_menu(action)
        {
            return false;
        }
        let ran = catch_unwind(AssertUnwindSafe(|| self.run_ime_edit(id, &input, edit)));
        self.finish_then_wipe(ran);
        true
    }

    fn run_ime_edit(&self, id: ElementId, input: &TextInputSlot, edit: ImeEdit) {
        let buffer = input.buffer;
        match edit {
            ImeEdit::Commit { text, cursor } => {
                self.keyboard_insert(id, input, text, cursor, false)
            }
            ImeEdit::Compose { text, cursor } => {
                self.keyboard_insert(id, input, text, cursor, true)
            }
            ImeEdit::ComposeRegion { start, end } => {
                self.keyboard_edit(input, |b| b.set_composing_region_utf16(start, end));
            }
            ImeEdit::FinishComposing => self.keyboard_edit(input, EditBuffer::finish_composing),
            ImeEdit::DeleteSurrounding { before, after } => {
                self.keyboard_edit(input, |b| b.delete_surrounding_utf16(before, after));
            }
            ImeEdit::DeleteSurroundingCodePoints { before, after } => {
                self.keyboard_edit(input, |b| b.delete_surrounding_code_points(before, after));
            }
            ImeEdit::SetSelection { start, end } => {
                self.keyboard_edit(input, |b| b.set_selection_utf16(start, end));
            }
            ImeEdit::BeginBatch => {
                let mut ime = self.ime.borrow_mut();
                ime.batch = ime.batch.saturating_add(1);
            }
            ImeEdit::EndBatch => {
                let mut ime = self.ime.borrow_mut();
                ime.batch = ime.batch.saturating_sub(1);
            }
            ImeEdit::Action(a) => self.call(id, ime_action_slot, |h| h(a)),
            ImeEdit::Menu(m) => {
                // The field's `on_menu` copies by what the buffer says it is.
                self.secure_buffer(input);
                self.call(id, menu_slot, |h| h(m))
            }
            ImeEdit::Reset => {
                self.finish_composing(buffer);
                let config = self.config_of(input);
                let seen = self
                    .rt
                    .enter(|| untrack(|| buffer.with(|b| Reported::of(config, b))));
                let mut ime = self.ime.borrow_mut();
                ime.batch = 0;
                ime.pending = false;
                // The new connection reads the field's state itself.
                ime.restart = false;
                ime.reported = (!config.read_only).then_some(seen);
            }
        }
    }

    fn config_of(&self, input: &TextInputSlot) -> InputConfig {
        self.rt.enter(|| untrack(|| (input.config)()))
    }

    fn is_read_only_input(&self, input: &TextInputSlot) -> bool {
        self.config_of(input).read_only
    }

    /// Whether `input` is a secret to the keyboard, by its config or by its buffer. Either one
    /// alone is enough.
    fn is_secret_input(&self, input: &TextInputSlot) -> bool {
        matches!(self.keyboard_config(input).kind, InputKind::Secret { .. })
    }

    /// `input`'s config as the keyboard is told it.
    fn keyboard_config(&self, input: &TextInputSlot) -> InputConfig {
        let buffer = input.buffer;
        self.rt.enter(|| {
            let config = untrack(|| (input.config)());
            let secret = untrack(|| buffer.try_with(EditBuffer::is_secret)) == Some(true);
            config.for_keyboard(secret)
        })
    }

    /// Ends `buffer`'s composition and keeps its text. Returns whether it wrote the buffer, whose
    /// effects then need a flush.
    fn finish_composing(&self, buffer: Signal<EditBuffer>) -> bool {
        self.rt.enter(|| {
            let composing = untrack(|| buffer.try_with(|b| b.composing().is_some())) == Some(true);
            if composing {
                buffer.update(EditBuffer::finish_composing);
            }
            composing
        })
    }

    /// Text of the focused field for the keyboard: up to `n` UTF-16 units before or after the
    /// selection, the selected text (`None` for an empty selection), or a UTF-16 range, clamped to
    /// the text. A secret answers one `•` per UTF-16 unit, so that offsets still fit. `None` when
    /// no focused field has the keyboard.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_text(&self, which: ImeText) -> Option<String> {
        let (_, input) = self.keyboard_input()?;
        let buffer = input.buffer;
        let secret = self.is_secret_input(&input);
        let mut text = self.rt.enter(|| {
            untrack(|| {
                buffer.with(|b| match which {
                    ImeText::Before(n) => Some(b.text_before_utf16(n)),
                    ImeText::After(n) => Some(b.text_after_utf16(n)),
                    ImeText::Selected => {
                        (!b.selection().is_empty()).then(|| b.selected_text_for_ime())
                    }
                    ImeText::Range { start, end } => Some(b.text_utf16(start, end)),
                })
            })
        })?;
        // A secret field over a plain buffer gave its text, which must not leave the app.
        if secret {
            let units = text.encode_utf16().count();
            wipe(&mut text);
            text = std::iter::repeat_n(BULLET, units).collect();
        }
        Some(text)
    }

    /// The focused field's selection and composing range, and its length, in UTF-16 units. `None`
    /// when no focused field has the keyboard.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_selection(&self) -> Option<(ImeSelection, usize)> {
        let (_, input) = self.keyboard_input()?;
        let buffer = input.buffer;
        Some(self.rt.enter(|| untrack(|| buffer.with(ime_selection))))
    }

    /// The focused field's config, for the platform to set up the keyboard. `None` when no focused
    /// field has the keyboard.
    ///
    /// A field over a secret buffer ([`EditBuffer::new_secret`]) is a masked [`InputKind::Secret`]
    /// whatever its config says. A secret asks for no suggestions and is always one line, since
    /// Android has no multi-line password input type.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn input_config(&self) -> Option<InputConfig> {
        let (_, input) = self.keyboard_input()?;
        Some(self.keyboard_config(&input))
    }

    /// The element that has the keyboard focus ([`Env::focus`]). A host that repeats a held key
    /// compares it with the one at the press, so the key does not go on typing into another
    /// element.
    pub fn focused_element(&self) -> Option<ElementId> {
        let focus = self.env.focus;
        self.rt.enter(|| focus.get_untracked())
    }

    /// Handles one key press. Returns false for a key nothing in the app takes, so that the
    /// platform can act on it.
    ///
    /// A key goes to the first of these that takes it: the focused field's open menu
    /// ([`BuildCx::on_menu_key`]), Tab, the context-menu key, the focused field, claimed keys, the
    /// adjustable element, arrow moves of the focus, Enter and Space on the focused element,
    /// shortcuts.
    ///
    /// The focus order holds what an accessibility service can focus, in tree order, with an
    /// element's on-top children after its others. While a [modal](crate::Semantics::modal) element
    /// is shown, it holds only what is inside that one.
    ///
    /// - **Tab** and **Shift+Tab** move the focus to the next and the previous element and wrap at
    ///   the ends. With nothing focused they start at the first or last one that no bar of its
    ///   scroller covers ([`BuildCx::bind_content_inset`]). A soft keyboard's Tab moves only
    ///   between text inputs.
    /// - **A [focus group](BuildCx::set_focus_group)** is one Tab stop, entered at its selected
    ///   member. Arrows stay inside it and stop at its ends.
    /// - **In a scroller** ([`BuildCx::on_scroll_page`]) a move that would leave it pages it
    ///   instead while it can page that way. After the next paint the focus goes on to the first
    ///   element the page brought into view, unless other input came first. An arrow pages only a
    ///   scroller along its axis.
    /// - **The context-menu key** calls the nearest [`on_context_key`](BuildCx::on_context_key)
    ///   handler from the focus up.
    /// - **Claimed keys** ([`BuildCx::on_key`]): while no field has the focus, any key but Tab goes
    ///   to the key handlers from the focus up until one takes it. Hidden and disabled elements are
    ///   passed over.
    /// - **An adjustable element** ([`BuildCx::on_adjust`]) with the focus steps up on Right and Up
    ///   and down on Left and Down. Home and End set the ends of its
    ///   [range](crate::Semantics::range), Page Up and Page Down move it by a tenth.
    /// - **Arrows** move the focus back (Up, Left) and on (Down, Right), unless a container takes
    ///   them ([`BuildCx::on_arrow_key`]).
    /// - **Enter** and **Space** click the focused element, as an accessibility service does.
    /// - **A [shortcut](BuildCx::on_shortcut)** runs for a key that nothing above took.
    ///
    /// The focused field takes these keys:
    ///
    /// - **Arrows** move the caret, by word with Ctrl, and extend the selection with Shift. An
    ///   unmodified hardware Up or Down moves the focus instead when it would leave the field's
    ///   text.
    /// - **Home** and **End** go to the line's edges, with Ctrl to the text's.
    /// - **Backspace**, **Delete** and characters edit at the selection. A character that the
    ///   field's [edit filter](crate::EditFilter) refuses is still taken.
    /// - **Enter** runs the config's action in a one-line field and types a newline in a multiline
    ///   one.
    /// - **Ctrl+A**, **Ctrl+C**, **Ctrl+X** and **Ctrl+V** go to `on_menu`. Copy and cut do nothing
    ///   on a field that [allows no copy](InputConfig::copy_allowed). [`App::set_field_key_rules`]
    ///   adds platform variants.
    ///
    /// A [read-only](InputConfig::read_only) field leaves the keys that would edit it.
    ///
    /// The repeats of a held key are taken but do not click, open a menu, run a shortcut or submit
    /// a field again.
    ///
    /// A key that moved the focus, paged, clicked, adjusted or was claimed shows the [focus
    /// ring](crate::Semantics::focus_ring) until the next touch or accessibility action. The
    /// effects a key wakes run before this returns.
    ///
    /// # Panics
    ///
    /// When a handler or an effect panics. The handler is kept.
    pub fn key_event(&mut self, e: KeyEvent) -> bool {
        self.pending_step.set(None);
        if !e.soft {
            // No flush here: one before the key would start a field's input early.
            self.note_input(false);
        }
        self.run_then_wipe(|app| {
            let mut routed = app.route_key(e);
            if routed == Routed::Unhandled {
                routed = app.shortcut_key(e);
            }
            if routed == Routed::Moved && !app.key_mode.replace(true) {
                app.sync_ring();
            }
            routed != Routed::Unhandled
        })
    }

    fn route_key(&self, e: KeyEvent) -> Routed {
        let KeyEvent {
            key,
            modifiers: mods,
            repeat,
            soft,
            code: _,
        } = e;
        let plain = mods == Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let routed = self.menu_key(e);
        if routed != Routed::Unhandled {
            return routed;
        }
        if key == Key::Tab {
            let moved = (plain || mods == shift)
                && self.move_focus(Move {
                    forward: !mods.shift,
                    axis: None,
                    inputs_only: soft,
                });
            return Routed::moved(moved);
        }
        if key == Key::ContextMenu {
            let routed = self.context_key(repeat);
            if routed != Routed::Unhandled {
                return routed;
            }
        }
        if let Some((id, input)) = self.keyboard_input() {
            return self.field_key(id, &input, e);
        }
        if self.focused_input().is_some() {
            return Routed::Unhandled;
        }
        let claimed = self.claimed_key(e);
        if !plain || claimed != Routed::Unhandled {
            return claimed;
        }
        let adjusted = self.adjust_key(key);
        if adjusted != Routed::Unhandled {
            return adjusted;
        }
        let step = |forward, axis| {
            Routed::moved(self.move_focus(Move {
                forward,
                axis: Some(axis),
                inputs_only: false,
            }))
        };
        let arrow = matches!(key, Key::Up | Key::Down | Key::Left | Key::Right);
        if arrow && self.arrow_taken(key) {
            return Routed::Moved;
        }
        match key {
            Key::Up => step(false, Axis::Vertical),
            Key::Down => step(true, Axis::Vertical),
            Key::Left => step(false, Axis::Horizontal),
            Key::Right => step(true, Axis::Horizontal),
            Key::Enter | Key::Char(' ') => self.key_click(repeat),
            _ => Routed::Unhandled,
        }
    }

    fn field_key(&self, id: ElementId, input: &TextInputSlot, e: KeyEvent) -> Routed {
        let config = self.config_of(input);
        let multiline = config.kind == InputKind::Multiline;
        let Some(command) = key_command(e.key, e.modifiers, multiline, self.field_key_rules) else {
            return Routed::Unhandled;
        };
        // Moves, Copy, Select all and the Enter action still work.
        if config.read_only
            && matches!(
                command,
                KeyCommand::Backspace | KeyCommand::Delete | KeyCommand::Insert(_)
            )
        {
            return Routed::Unhandled;
        }
        if let KeyCommand::Menu(action) = command
            && config.refuses_menu(action)
        {
            // Taken, or an app shortcut on the same key would run in its place.
            return Routed::Edited;
        }
        // A held Enter runs the action once: each repeat could be another sign-in.
        if command == KeyCommand::Action && e.repeat {
            let has_action = self
                .tree
                .borrow()
                .elements
                .get(id)
                .is_some_and(|el| el.rare.on_ime_action.is_some());
            return if has_action {
                Routed::Edited
            } else {
                Routed::Unhandled
            };
        }
        if let KeyCommand::Line(lines, false) = command
            && !e.soft
            && e.modifiers == Modifiers::default()
            && self.leaves_field(input, multiline, lines > 0)
            && (self.arrow_taken(if lines > 0 { Key::Down } else { Key::Up })
                || self.move_focus(Move {
                    forward: lines > 0,
                    axis: Some(Axis::Vertical),
                    inputs_only: false,
                }))
        {
            return Routed::Moved;
        }
        let ran = catch_unwind(AssertUnwindSafe(|| {
            self.run_key(id, input, config, command)
        }));
        if self.flush_then_finish(ran) {
            Routed::Edited
        } else {
            Routed::Unhandled
        }
    }

    /// Whether Down (Up when `!down`) leaves the field instead of moving its caret: always in a
    /// one-line field, and from the last (first) painted line of a multiline one with nothing
    /// selected.
    fn leaves_field(&self, input: &TextInputSlot, multiline: bool, down: bool) -> bool {
        if !multiline {
            return true;
        }
        let (buffer, editable) = (input.buffer, input.editable);
        self.rt.enter(|| {
            let (focus, caret) = untrack(|| buffer.with(|b| (b.focus(), b.selection().is_empty())));
            caret && editable.on_edge_line(focus, down) == Some(true)
        })
    }

    /// Moves the focus one step through the focus order, then flushes. Returns whether it moved or
    /// a scroller paged instead.
    fn move_focus(&self, m: Move) -> bool {
        let focus = self.env.focus;
        let from = self.rt.enter(|| focus.get_untracked());
        let order = {
            let tree = self.tree.borrow();
            let alive = |e| self.input_of(e).is_some();
            accessibility::focus_order(&tree, &self.hits, &alive, from, m.inputs_only)
        };
        let behind_modal = from.is_some_and(|f| {
            let tree = self.tree.borrow();
            accessibility::modal_root(&tree, &self.hits).is_some_and(|modal| !tree.within(f, modal))
        });
        // An arrow inside a focus group stays in it, except when a modal element covers the group.
        let in_group = m.axis.is_some() && order.starts_in_group() && !behind_modal;
        let next = if in_group {
            self.group_neighbour(&order, from, m.forward)
                .map(|e| (e, false))
        } else {
            self.step_into_view(&order, from, m.forward)
        };
        // Rows beyond a scroller's edge are not painted and so not in the order. A move that would
        // leave the scroller pages it first. A Tab leaves a whole group, so scrollers inside it do
        // not count.
        let around = match order.own_group() {
            Some(group) => self
                .tree
                .borrow()
                .elements
                .get(group)
                .and_then(|g| g.parent),
            None => from,
        };
        // Going back, a pinned element lies above the rows the scroller could still show.
        let (from_pinned, to_pinned) = {
            let tree = self.tree.borrow();
            let back = |e: ElementId| !m.forward && tree.in_pinned(e);
            (from.is_some_and(back), next.is_some_and(|(e, _)| back(e)))
        };
        if let Some(scroller) = around
            .filter(|_| !behind_modal && !in_group && !from_pinned)
            .and_then(|e| self.scroller_of(e, m.axis))
        {
            let leaves = next.is_none_or(|(next, wrapped)| {
                wrapped || to_pinned || !self.tree.borrow().within(next, scroller)
            });
            if leaves && self.page(scroller, m.forward) {
                // The user paged away from the focus. A reveal still due for it would undo the
                // page.
                self.reveal_focus(false);
                self.pending_step.set(Some(PendingStep {
                    scroller,
                    from,
                    forward: m.forward,
                    inputs_only: m.inputs_only,
                }));
                self.flush();
                return true;
            }
        }
        let Some((next, _)) = next.filter(|&(next, _)| Some(next) != from) else {
            return false;
        };
        let next = self.group_entry(&order, next);
        self.rt.enter(|| focus.set(Some(next)));
        self.flush();
        true
    }

    /// The next stop of `order` from `from`. With nothing focused it is the first stop clear of the
    /// bars over its scrollers, so that nothing scrolls, or the first stop when none is.
    fn step_into_view(
        &self,
        order: &FocusOrder,
        from: Option<ElementId>,
        forward: bool,
    ) -> Option<(ElementId, bool)> {
        if from.is_none() {
            let tree = self.tree.borrow();
            let clear = |&e: &ElementId| inset::clear_behind(&tree, &self.hits, e, forward);
            if let Some(e) = order.entries(forward).find(clear) {
                return Some((e, false));
            }
        }
        order.step(forward)
    }

    /// Where a move to `next` lands: the chosen member of the focus group it enters, even when that
    /// one is scrolled out of view.
    fn group_entry(&self, order: &FocusOrder, next: ElementId) -> ElementId {
        let Some(group) = order.enters_unchosen(next) else {
            return next;
        };
        let alive = |e| self.input_of(e).is_some();
        let chosen = accessibility::Member::Chosen;
        accessibility::out_of_view(&self.tree.borrow(), &alive, group, chosen, &|_| false)
            .unwrap_or(next)
    }

    /// Where an arrow goes inside the focus group of `from`: to the neighbour that shows, else to
    /// one that is scrolled out of view.
    fn group_neighbour(
        &self,
        order: &FocusOrder,
        from: Option<ElementId>,
        forward: bool,
    ) -> Option<ElementId> {
        order.step_in_group(forward).or_else(|| {
            let (from, group) = (from?, order.own_group()?);
            let wanted = if forward {
                accessibility::Member::After(from)
            } else {
                accessibility::Member::Before(from)
            };
            let alive = |e| self.input_of(e).is_some();
            accessibility::out_of_view(&self.tree.borrow(), &alive, group, wanted, &|_| false)
        })
    }

    /// Pages `scroller`. Returns whether it moved, which counts as a press on it ([`Env::press`]).
    fn page(&self, scroller: ElementId, forward: bool) -> bool {
        let step = if forward {
            ScrollStep::Forward
        } else {
            ScrollStep::Back
        };
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let mut paged = false;
            self.call(scroller, scroll_page_slot, |h| paged = h(step));
            paged
        }));
        match ran {
            Ok(paged) => {
                if paged {
                    self.note_press(Some(scroller));
                }
                paged
            }
            Err(p) => self.flush_then_finish(Err(p)),
        }
    }

    /// After a paint, finishes the step a page put off, if the focus is still where the page left
    /// it or its element was removed. The focus goes to the next element inside the scroller, else
    /// to the scroller itself when it is a [stop](accessibility::scroll_stops), else it stays.
    fn finish_pending_step(&self) {
        let Some(p) = self.pending_step.take() else {
            return;
        };
        let focus = self.env.focus;
        let now = self.rt.enter(|| focus.get_untracked());
        let target = {
            let tree = self.tree.borrow();
            let from = p.from.filter(|&f| tree.elements.contains(f));
            if now != p.from && !(now.is_none() && from.is_none()) {
                return;
            }
            let alive = |e| self.input_of(e).is_some();
            let order = accessibility::focus_order(&tree, &self.hits, &alive, from, p.inputs_only);
            let inside = |e: ElementId| tree.within(e, p.scroller) && !tree.in_pinned(e);
            let next = match from {
                Some(_) => order.step(p.forward).map(|(e, _)| e).filter(|&e| inside(e)),
                None if p.forward => order.ids().find(|&e| inside(e)),
                None => order.ids().rfind(|&e| inside(e)),
            };
            let next = next.map(|e| self.group_entry(&order, e));
            next.or_else(|| order.ids().any(|e| e == p.scroller).then_some(p.scroller))
        };
        if target.is_some() && target != now {
            self.rt.enter(|| focus.set(target));
            self.flush();
        }
    }

    /// Enter or Space with no field focused: clicks the focused element, as an accessibility
    /// service does. A `repeat` is taken without a click.
    fn key_click(&self, repeat: bool) -> Routed {
        let focus = self.env.focus;
        let Some(e) = self.rt.enter(|| focus.get_untracked()) else {
            return Routed::Unhandled;
        };
        if !accessibility::shown_or_new(&self.tree.borrow(), &self.hits, e)
            || !self.a11y_focusable(e)
        {
            return Routed::Unhandled;
        }
        // Inside the guarded section, since a memo behind the enabled value may panic.
        let routed = catch_unwind(AssertUnwindSafe(|| {
            if !self.activation_open(e) {
                return Routed::Unhandled;
            }
            if repeat {
                return Routed::Moved;
            }
            self.note_press(Some(e));
            let painted = self.hits.iter().any(|h| h.id == e);
            Routed::moved(if painted {
                self.a11y_click(e)
            } else {
                self.new_click(e)
            })
        }));
        self.flush_then_finish(routed)
    }

    /// A click on `e`, which has no painted box yet: its `on_activate`, else its `on_tap`. A
    /// handler that needs a position gets no click. The caller has checked the enabled value.
    fn new_click(&self, e: ElementId) -> bool {
        if self.call_at(e, &activate_slot, |h| h()) {
            return true;
        }
        self.call_at(e, &tap_slot, |h| h())
    }

    /// Calls the nearest [`on_context_key`](BuildCx::on_context_key) handler from the focus up. A
    /// `repeat` is taken without a call.
    fn context_key(&self, repeat: bool) -> Routed {
        let focus = self.env.focus;
        let Some(from) = self.rt.enter(|| focus.get_untracked()) else {
            return Routed::Unhandled;
        };
        let target = {
            let tree = self.tree.borrow();
            let mut cur = Some(from);
            let mut found = None;
            // `Tree::set_children` refuses cycles. The bound is a second guard.
            for _ in 0..=tree.elements.len() {
                let Some(el) = cur.and_then(|id| tree.elements.get(id)) else {
                    break;
                };
                if el.rare.on_context_key.is_some() {
                    found = cur.filter(|_| !accessibility::disabled(el));
                    break;
                }
                cur = el.parent;
            }
            found
        };
        let Some(target) = target else {
            return Routed::Unhandled;
        };
        if repeat {
            return Routed::Moved;
        }
        let ran = catch_unwind(AssertUnwindSafe(|| {
            self.call_at(target, &context_key_slot, |h| h())
        }));
        Routed::moved(self.flush_then_finish(ran))
    }

    fn run_key(
        &self,
        id: ElementId,
        input: &TextInputSlot,
        config: InputConfig,
        command: KeyCommand,
    ) -> bool {
        let buffer = input.buffer;
        let mut handled = true;
        if !matches!(command, KeyCommand::Line(..)) {
            // Any other key ends the run of line moves that kept the goal x.
            self.ime.borrow_mut().goal = None;
        }
        match command {
            KeyCommand::Action => {
                handled = false;
                self.call(id, ime_action_slot, |h| {
                    handled = true;
                    h(config.action);
                });
            }
            KeyCommand::Menu(m) => {
                handled = false;
                self.secure_buffer(input);
                self.call(id, menu_slot, |h| {
                    handled = true;
                    h(m);
                });
            }
            KeyCommand::Move(m, extend) => self.keyboard_edit(input, |b| b.move_caret(m, extend)),
            KeyCommand::Line(lines, extend) => self.line_key(input, lines, extend),
            KeyCommand::Edge(end, extend) => {
                let (anchor, focus) = self
                    .rt
                    .enter(|| untrack(|| buffer.with(|b| (b.anchor(), b.focus()))));
                let editable = input.editable;
                match self.rt.enter(|| editable.line_edge(focus, end)) {
                    Some(to) => self.keyboard_edit(input, |b| select_to(b, anchor, to, extend)),
                    // Not painted yet: the text's own edge.
                    None => {
                        let m = if end {
                            CaretMotion::End
                        } else {
                            CaretMotion::Start
                        };
                        self.keyboard_edit(input, |b| b.move_caret(m, extend));
                    }
                }
            }
            KeyCommand::Backspace => self.keyboard_edit(input, EditBuffer::backspace),
            KeyCommand::Delete => self.keyboard_edit(input, EditBuffer::delete_forward),
            KeyCommand::Insert(c) => self.typed_insert(id, input, c),
        }
        handled
    }

    /// Moves the caret `lines` through the field's last painted layout. Keeps the goal x while the
    /// caret is where the previous Up or Down left it.
    fn line_key(&self, input: &TextInputSlot, lines: i32, extend: bool) {
        let buffer = input.buffer;
        let (anchor, focus, selection, revision) = self.rt.enter(|| {
            untrack(|| buffer.with(|b| (b.anchor(), b.focus(), b.selection(), b.revision())))
        });
        if !extend && !selection.is_empty() {
            // A selection collapses first, as in Android's `Selection.moveUp` and `moveDown`.
            let to = if lines < 0 {
                selection.start
            } else {
                selection.end
            };
            self.keyboard_edit(input, |b| b.set_caret(to));
            return;
        }
        let goal = self
            .ime
            .borrow()
            .goal
            .filter(|g| g.focus == focus && g.revision == revision)
            .map(|g| g.x);
        let editable = input.editable;
        let Some((to, x)) = self.rt.enter(|| editable.line_motion(focus, lines, goal)) else {
            // Not painted yet: the text's own edge.
            let m = if lines < 0 {
                CaretMotion::Start
            } else {
                CaretMotion::End
            };
            self.keyboard_edit(input, |b| b.move_caret(m, extend));
            return;
        };
        self.keyboard_edit(input, |b| select_to(b, anchor, to, extend));
        let (focus, revision) = self
            .rt
            .enter(|| untrack(|| buffer.with(|b| (b.focus(), b.revision()))));
        self.ime.borrow_mut().goal = Some(Goal { x, focus, revision });
    }

    /// Pastes `text`, the answer to a [`PlatformRequest::Paste`], over the focused field's
    /// selection, as much of it as fits. Returns false without a focused field and for a
    /// [read-only](InputConfig::read_only) one. The field's [edit filter](crate::EditFilter) runs
    /// on the text first.
    ///
    /// # Panics
    ///
    /// When the edit filter panics, with the buffer unchanged, or when an effect does.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn paste(&mut self, text: &str) -> bool {
        self.pending_step.set(None);
        let Some((id, input)) = self.keyboard_input() else {
            return false;
        };
        if self.is_read_only_input(&input) {
            return false;
        }
        let ran = catch_unwind(AssertUnwindSafe(|| {
            if !text.is_empty() {
                self.paste_insert(id, &input, text);
            }
        }));
        self.finish_then_wipe(ran);
        true
    }

    /// Tells the app that the [`PlatformRequest::Copy`] with `serial` is on the clipboard. If it
    /// belonged to a [`clipboard_cut`](crate::clipboard_cut), the cut text is deleted now, provided
    /// the text, the selection and the focus are unchanged. Returns whether a buffer changed. A
    /// copy that failed must not be confirmed, so its text stays.
    ///
    /// # Panics
    ///
    /// When an effect panics.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn confirm_copy(&mut self, serial: u64) -> bool {
        let Some(cut) = self.outbox.take_cut(serial) else {
            return false;
        };
        if !cut
            .element
            .is_some_and(|e| self.cut_field_usable(e, cut.buffer))
        {
            return false;
        }
        // A field that has turned secret keeps its text: `cut` would return a copy that nothing
        // wipes.
        if let Some(input) = cut.element.and_then(|e| self.input_of(e)) {
            self.secure_buffer(&input);
            if self.is_secret_input(&input) {
                // `secure_buffer` may have written the buffer.
                self.flush_then_wipe();
                return false;
            }
        }
        let cut_now = self.rt.enter(|| {
            let buffer = cut.buffer;
            let same = untrack(|| {
                buffer.try_with(|b| b.revision() == cut.revision && b.selection() == cut.range)
            }) == Some(true);
            if same {
                buffer.update(|b| drop(b.cut()));
            }
            same
        });
        self.flush_then_wipe();
        cut_now
    }

    /// Takes the platform requests queued since the last call, oldest first. The host calls it
    /// after every call into the app, frames included.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_requests(&mut self) -> Vec<PlatformRequest> {
        self.outbox.take()
    }

    /// Edits the focused field's buffer for the keyboard or a key. The keyboard knows the new text,
    /// so it gets a selection report and not a restart.
    fn keyboard_edit(&self, input: &TextInputSlot, f: impl FnOnce(&mut EditBuffer)) {
        self.secure_buffer(input);
        let buffer = input.buffer;
        let revision = self.rt.enter(|| {
            buffer.update(f);
            untrack(|| buffer.with(EditBuffer::revision))
        });
        let mut ime = self.ime.borrow_mut();
        if let Some(r) = ime.reported.as_mut() {
            r.revision = revision;
        }
        ime.pending = true;
    }

    #[cfg(test)]
    pub(crate) fn input_target(&self) -> Option<ElementId> {
        self.focused_input().map(|(id, _)| id)
    }

    /// The focused element ([`Env::focus`]) and its text input, if it has a live one.
    ///
    /// Keyboard and key calls use [`App::keyboard_input`] instead: a flush that hit its round cap
    /// may have moved the focus after the keyboard was last started.
    fn focused_input(&self) -> Option<(ElementId, TextInputSlot)> {
        let focus = self.env.focus;
        let id = self.rt.enter(|| focus.get_untracked())?;
        self.input_of(id).map(|input| (id, input))
    }

    /// What keyboard and key calls edit: the [focused input](App::focused_input), once the keyboard
    /// was started for it.
    fn keyboard_input(&self) -> Option<(ElementId, TextInputSlot)> {
        let started = self.ime.borrow().focused;
        self.focused_input().filter(|&(id, _)| started == Some(id))
    }

    /// Whether `e` is the field that key calls edit and is not read-only.
    fn keyboard_wanted(&self, e: ElementId) -> bool {
        self.keyboard_input()
            .is_some_and(|(id, input)| id == e && !self.is_read_only_input(&input))
    }

    fn input_of(&self, id: ElementId) -> Option<TextInputSlot> {
        let input = {
            let tree = self.tree.borrow();
            tree.elements.get(id)?.rare.text_input.clone()?
        };
        let buffer = input.buffer;
        self.rt.enter(|| buffer.is_alive()).then_some(input)
    }

    /// After a flush: applies a waiting [focus request](crate::FocusHandle::focus), drops the focus
    /// of an element no longer attached to the root, and tells the keyboard what changed. A request
    /// that moved the focus returns at once, so its effects run before the keyboard hears of it.
    ///
    /// Returns whether it wrote the focus or a buffer, which needs another flush.
    fn sync_input(&self) -> Synced {
        let focus_signal = self.env.focus;
        match self
            .rt
            .enter(|| focus_handle::apply_request(&self.tree, &self.hits, focus_signal))
        {
            Applied::Moved => return Synced::Wrote,
            Applied::FellBack => return Synced::FellBack,
            Applied::AlreadyFocused(e) => {
                if self.keyboard_wanted(e) {
                    self.outbox.push(PlatformRequest::ShowKeyboard);
                }
            }
            Applied::Nothing => {}
        }
        let mut wrote = false;
        // Checked after the flush, so an element detached and attached again within it keeps the
        // focus.
        if let Some(id) = self.rt.enter(|| focus_signal.get_untracked()) {
            let attached = {
                let tree = self.tree.borrow();
                tree.root.is_some_and(|r| tree.within(id, r))
            };
            if !attached {
                self.rt.enter(|| focus_signal.set(None));
                wrote = true;
            }
        }
        if let Some((id, input)) = self.focused_input() {
            return Synced::of(self.report(id, &input));
        }
        let (left, keyboard_up) = {
            let ime = self.ime.borrow();
            (ime.focused, ime.reported.is_some())
        };
        if left.is_some() {
            self.ime.borrow_mut().clear();
            // A read-only field has started no keyboard.
            if keyboard_up {
                self.outbox.push(PlatformRequest::HideKeyboard);
            }
            wrote |= self.leave(left);
        }
        Synced::of(wrote)
    }

    /// Ends the composition of the field the focus left and keeps its text, as Android's
    /// `closeConnection` does. Returns whether it wrote the buffer.
    fn leave(&self, left: Option<ElementId>) -> bool {
        left.and_then(|id| self.input_of(id))
            .is_some_and(|input| self.finish_composing(input.buffer))
    }

    /// Hides the keyboard for a focused read-only input `id` and ends its composition. The input
    /// stays the target of key calls, so selecting and copying work. Returns whether it wrote the
    /// buffer.
    fn hold_read_only(&self, id: ElementId, buffer: Signal<EditBuffer>) -> bool {
        let finished = self.finish_composing(buffer);
        let mut ime = self.ime.borrow_mut();
        let keyboard_up = ime.reported.take().is_some();
        ime.focused = Some(id);
        ime.batch = 0;
        ime.pending = false;
        drop(ime);
        if keyboard_up {
            self.outbox.push(PlatformRequest::HideKeyboard);
        }
        finished
    }

    /// Tells the keyboard about the focused input `id`: `StartInput` when the focus, the config or
    /// the text changed behind the keyboard's back, or `SelectionChanged` when the selection moved
    /// or a keyboard edit waits for its report. An open batch holds back what the keyboard's own
    /// edits caused. Returns whether it wrote a buffer.
    fn report(&self, id: ElementId, input: &TextInputSlot) -> bool {
        let left = self.ime.borrow().focused.filter(|&f| f != id);
        let wrote = self.leave(left) | self.secure_buffer(input);
        let buffer = input.buffer;
        let config = self.config_of(input);
        let (seen, focus) = self
            .rt
            .enter(|| untrack(|| buffer.with(|b| (Reported::of(config, b), b.focus()))));
        let mut ime = self.ime.borrow_mut();
        // The goal x lasts only while the caret is where the last Up or Down put it.
        if ime
            .goal
            .is_some_and(|g| g.focus != focus || g.revision != seen.revision)
        {
            ime.goal = None;
        }
        if config.read_only {
            drop(ime);
            return wrote | self.hold_read_only(id, buffer);
        }
        let focus_moved = ime.focused != Some(id);
        // The filter's restart waits for the end of the outermost batch, which is one edit to the
        // keyboard.
        let restart = focus_moved
            || (ime.restart && ime.batch == 0)
            || ime
                .reported
                .as_ref()
                .is_none_or(|r| r.config != seen.config || r.revision != seen.revision);
        let request = if restart {
            if focus_moved {
                ime.goal = None;
            }
            let config = seen.config;
            ime.focused = Some(id);
            ime.batch = 0;
            ime.pending = false;
            ime.restart = false;
            ime.reported = Some(seen);
            drop(ime);
            let (selection, len_utf16) = self.rt.enter(|| untrack(|| buffer.with(ime_selection)));
            PlatformRequest::StartInput {
                config,
                selection,
                len_utf16,
                focus_moved,
            }
        } else {
            let moved = ime
                .reported
                .as_ref()
                .is_some_and(|r| r.selection != seen.selection || r.composing != seen.composing);
            if ime.batch > 0 || !(moved || ime.pending) {
                return wrote;
            }
            ime.pending = false;
            ime.reported = Some(seen);
            drop(ime);
            let (selection, _) = self.rt.enter(|| untrack(|| buffer.with(ime_selection)));
            PlatformRequest::SelectionChanged(selection)
        };
        self.outbox.push(request);
        wrote
    }

    /// Limits the new glyphs a frame draws, so that a page full of letters never shown before does
    /// not hold the frame up. The budget is larger for a frame in which all text is new.
    ///
    /// Lines beyond the budget are left out whole and follow in the next frames, which are wanted
    /// until the last one is there ([`FrameOutput::wants_next`]). The layout and the accessibility
    /// tree are complete from the first frame. See [`TextPainter::begin_frame`].
    ///
    /// Off by default, so a test draws every line in one frame.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_first_draws_bounded(&mut self, on: bool) {
        self.first_draws_bounded = on;
    }

    /// The text painter, from which the host takes the atlas uploads.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn text_painter_mut(&mut self) -> &mut TextPainter {
        &mut self.text
    }

    /// Gives back a scene the renderer is done with. The next frame reuses its memory. One scene is
    /// kept, and one with far more room than the last frame needed is dropped. A scene drawn before
    /// a wipe ([`App::wipe_sensitive`]) is overwritten first.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn recycle_scene(&mut self, mut scene: Scene) {
        let oversized = scene
            .instance_capacities()
            .into_iter()
            .zip(self.last_drawn)
            .any(|(room, drawn)| room > SPARE_FLOOR && room > SPARE_SLACK * drawn);
        self.empty_returned_scene(&mut scene);
        if !oversized {
            self.spare_scene = Some(scene);
        }
    }

    /// Takes the warnings queued since the last call ([`warn`](crate::warn)), one per kind with its
    /// count, in the order each kind was first queued. They hold names and counts only, never text
    /// the app shows. The host logs them after every frame.
    ///
    /// The framework's own kinds are `LayoutTooDeep` (elements nested more than 256 levels deep
    /// were left out), `PluginEventsDropped` (the UI thread's inbox was full), `IconTooBig` and
    /// `IconMalformed` (see [`IconProblem::kind`](crate::IconProblem::kind)) and `WarningsDropped`.
    /// `framebind-widgets` adds `ListRowsCut`, `DialogButtonsCut` and `SnackbarWithoutHost`.
    pub fn take_warnings(&mut self) -> Vec<Warning> {
        self.warnings.take()
    }

    /// Lays out every text again at the next frame, because the painter has loaded a font (see
    /// `TextPainter::poll_fonts`). Text that waited for it then shows its glyphs.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn fonts_changed(&mut self) {
        self.tree.borrow_mut().relayout_text();
    }

    /// The revision of the focused field's buffer, which changes with every change of the text. A
    /// host that put text in the field compares it later to tell whether anything has rewritten the
    /// field. `None` when no focused field has the keyboard.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_revision(&self) -> Option<u64> {
        let (_, input) = self.keyboard_input()?;
        let buffer = input.buffer;
        Some(
            self.rt
                .enter(|| untrack(|| buffer.with(EditBuffer::revision))),
        )
    }
}

impl Drop for App {
    /// Wipes the requests the host never took, then closes the plugin bridge (pending calls end
    /// with `HostGone`) and the [`ui_channel`](crate::ui_channel) inbox (sends return `Closed`).
    /// Undelivered replies, events and values drop here, even when a bridge clone or a sender
    /// outlives the app.
    ///
    /// # Panics
    ///
    /// When a queued value's `Drop`, the wake hook or a waiting `spawn` job panics. The first panic
    /// is raised after everything has dropped, unless the thread is already unwinding.
    fn drop(&mut self) {
        self.wipe_queued_copies();
        self.plugins.bridge.close();
        drop(self.plugins.bridge.take_inbox());
        self.ui_inbox.close();
    }
}

/// The reveal of `editable` in its nearest `on_reveal` ancestor: its caret (`at_caret`) or its
/// whole box, with [`REVEAL_MARGIN_DP`] on both sides, where the next paint puts it. A culled
/// editor gives its whole box, since its caret is from an older paint. `below` dp are added past
/// the bottom along a vertical axis. `None` without such an ancestor.
fn reveal_request(
    tree: &Tree,
    hits: &[Hit],
    editable: ElementId,
    at_caret: bool,
    below: f32,
) -> Option<RevealRequest> {
    let mut lift = Lift::SELF;
    let mut cur = editable;
    let mut steps = 0;
    let (target_id, target) = loop {
        let el = tree.elements.get(cur)?;
        if el.covers_window {
            return None; // drawn at the window's corner, so no scroller moves it
        }
        let parent_id = el.parent?;
        let parent = tree.elements.get(parent_id)?;
        let f = tree.layout.frame(el.node);
        let parent_frame = tree.layout.frame(parent.node);
        lift = lift.up(
            (f.x, f.y),
            (parent_frame.w, parent_frame.h),
            &parent.transform,
        );
        if parent.rare.on_reveal.is_some() {
            break (parent_id, parent);
        }
        cur = parent_id;
        steps += 1;
        if steps > tree.elements.len() {
            return None; // a cycle, which `set_children` refuses
        }
    };
    let el = tree.elements.get(editable)?;
    let caret = el
        .text
        .as_ref()
        .and_then(|t| t.edit.as_ref())
        .and_then(|e| e.painted.as_ref())
        .map(|p| p.geometry.caret)
        .filter(|_| at_caret && painted_placement(hits, editable).is_some());
    // A whole box comes from the layout, so it needs no paint.
    let painted = caret.is_some() || !at_caret;
    let rect = caret.unwrap_or_else(|| {
        let f = tree.layout.frame(el.node);
        [0.0, 0.0, f.w, f.h]
    });
    let horizontal = target.rare.on_pan.is_some() && target.rare.pan_axis == Axis::Horizontal;
    let tf = tree.layout.frame(target.node);
    // The extent along the axis as drawn, with every scale on the way.
    let (start, len, offset, length, below) = if horizontal {
        (lift.k * rect[0], lift.k * rect[2], lift.at.0, tf.w, 0.0)
    } else {
        (lift.k * rect[1], lift.k * rect[3], lift.at.1, tf.h, below)
    };
    Some(RevealRequest {
        target: target_id,
        length,
        top: offset + start - REVEAL_MARGIN_DP,
        bottom: offset + start + len + REVEAL_MARGIN_DP + below,
        painted,
        transform: target.transform,
    })
}

/// The values of two steps that both had to run, or the first panic.
fn both<A, B>(
    first: std::thread::Result<A>,
    second: std::thread::Result<B>,
) -> std::thread::Result<(A, B)> {
    match (first, second) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Ok(_), Err(panic)) => Err(panic),
        (Err(panic), later) => {
            if let Err(later) = later {
                drop_panic_payload(later);
            }
            Err(panic)
        }
    }
}

/// Selects from `anchor` to `to` when extending, else puts the caret at `to`.
fn select_to(b: &mut EditBuffer, anchor: usize, to: usize, extend: bool) {
    if extend {
        b.select(anchor, to);
    } else {
        b.set_caret(to);
    }
}

/// A handler taken out of its element while it runs, so no tree borrow is held. Put back on drop
/// unless the element is gone or got a new handler meanwhile.
struct Lent<'a, H> {
    tree: &'a RefCell<Tree>,
    id: ElementId,
    slot: &'a dyn Fn(&mut Element) -> Option<&mut Option<H>>,
    handler: Option<H>,
}

impl<H> Drop for Lent<'_, H> {
    fn drop(&mut self) {
        let Some(handler) = self.handler.take() else {
            return;
        };
        let leftover = match self.tree.try_borrow_mut() {
            Ok(mut tree) => match tree.elements.get_mut(self.id).and_then(self.slot) {
                Some(slot) if slot.is_none() => {
                    *slot = Some(handler);
                    None
                }
                _ => Some(handler),
            },
            Err(_) => Some(handler),
        };
        drop(leftover);
    }
}

/// Measures text leaves in dp.
struct Measurer<'a> {
    elements: &'a mut Elements,
    text: &'a mut TextPainter,
    scale: f32,
    text_adjust: TextAdjust,
    calls: &'a mut u64,
}

fn finite_len(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

impl Measure for Measurer<'_> {
    fn measure(
        &mut self,
        node: NodeId,
        max_width: Option<f32>,
        _max_height: Option<f32>,
    ) -> (f32, f32) {
        *self.calls += 1;
        let s = self.scale;
        let text = self
            .elements
            .by_node(node)
            .and_then(|id| self.elements.get_mut(id))
            .and_then(|e| e.text.as_mut());
        let Some(text) = text else {
            return (0.0, 0.0);
        };
        let max_px = max_width.filter(|w| w.is_finite()).map(|w| w.max(0.0) * s);
        let laid = text.measure(self.text, self.text_adjust, max_px);
        (finite_len(laid.width / s), finite_len(laid.height / s))
    }
}
