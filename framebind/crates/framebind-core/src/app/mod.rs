//! The app: owns the runtime, the element tree and the text painter, and turns platform input
//! into frames.

mod a11y_mask;
mod adjust;
mod after_paint;
mod autofill;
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
// `BuildCx` is named only by the doc links.
#[cfg(doc)]
use crate::view::BuildCx;
use crate::view::{Env, View};
use crate::warnings::{Warning, Warnings, warnings};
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

/// Scales outside this range are clamped (real screens are about 0.75 to 4).
const MIN_SCALE: f32 = 0.25;
const MAX_SCALE: f32 = 16.0;
/// Font scales are clamped to this (phones offer about 0.85 to 2).
const MIN_FONT_SCALE: f32 = 0.5;
const MAX_FONT_SCALE: f32 = 3.0;
/// The widest font weight adjustment that still changes something: it takes any weight to
/// either end of 1..=1000. Wider ones count as this.
const MAX_FONT_WEIGHT_ADJUSTMENT: i32 =
    (framebind_text::weight::MAX - framebind_text::weight::MIN) as i32;

/// The first panic a touch's `Down` handlers raised, rethrown once every one has run.
type DownPanic = Option<Box<dyn std::any::Any + Send>>;

/// A frame signal is written only when a coordinate moved more than this (dp), so float noise
/// from a relayout does not wake its effects.
const FRAME_EPSILON_DP: f32 = 1e-3;

/// Flush-and-check rounds per flush: dropping a focus that went bad writes the focus signal,
/// whose effects run in the next round.
const FOCUS_ROUNDS: usize = 3;

/// How much room a reveal asks for before and after the caret (dp).
pub(crate) const REVEAL_MARGIN_DP: f32 = 16.0;

/// A recycled scene with room for more than this many times what the last frame drew of some
/// kind (and more than [`SPARE_FLOOR`] of it) is dropped, not reused: a scene that grew for one
/// long screen does not keep that memory for the life of the surface.
const SPARE_SLACK: usize = 4;
/// The room for instances of a kind a recycled scene always keeps: about 50 KiB of the largest
/// kind. Below it, dropping a spare would only cost allocations on the next frames.
const SPARE_FLOOR: usize = 1024;

/// The clear color when the root has no background.
const DEFAULT_CLEAR_LIGHT: Rgba = Rgba(255, 255, 255, 255);
const DEFAULT_CLEAR_DARK: Rgba = Rgba(0, 0, 0, 255);
/// The focus ring's colour when the element's visual names none: black, white when dark.
const DEFAULT_RING_LIGHT: Rgba = Rgba(0, 0, 0, 255);
const DEFAULT_RING_DARK: Rgba = Rgba(255, 255, 255, 255);

/// The clear colour of a root with no background.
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
    /// The root element's background, or white (black when dark) without one.
    pub clear: Rgba,
    /// Another frame is wanted: an animation is running, a timer is due within a frame,
    /// something changed while painting, or this frame's layout was cut off and the next one
    /// goes on with it (see [`FrameOutput::effects_capped`]). A finger resting on the screen
    /// wants none; its next move asks again (see [`App::pointer`]).
    pub wants_next: bool,
    /// A flush since the previous frame stopped at its round cap: effects kept re-scheduling
    /// each other, and the leftover work was dropped. Reported once, on the next frame that is
    /// drawn (a capped flush that changed nothing visible waits for one); the host should log it.
    ///
    /// Also set when this frame's layout kept moving [frame signals](crate::BuildCx::frame_signal)
    /// after 3 layout rounds: the frame is painted from the last layout, the signals that still
    /// differ keep their previous frame, and [`FrameOutput::wants_next`] asks for the next
    /// frame, which goes on from there. At most 8 such frames follow each other while nothing
    /// else changes the layout, and each one cut off reports it again: then a layout that never
    /// settles (a binding that grows with its own size) rests as last painted, until something
    /// else changes the layout. A layout that reads [`frame_time`](crate::frame_time) changes in
    /// each of those frames, and they count all the same.
    pub effects_capped: bool,
}

/// A UI: the element tree built once from a root view, plus everything needed to lay it out,
/// paint it and route pointer input to it. UI thread only.
pub struct App {
    // A clone of the runtime's own clock, dropped before the runtime so the runtime drops the
    // clock (and the timer callbacks in it) while it is current. `tests/teardown.rs` fails
    // when this clone, `plugins` or `ui_inbox` drops after `rt`.
    clock: Rc<Clock>,
    /// A clone of the runtime's outbox (it holds no user code).
    outbox: Rc<Outbox>,
    /// A clone of the runtime's host flings (they hold no user code).
    flings: Rc<HostFlings>,
    /// A clone of the runtime's plugin side, dropped before the runtime so the runtime drops
    /// the reply callbacks and listeners in it while it is current.
    plugins: Rc<PluginUi>,
    /// A clone of the runtime's UI channel inbox, dropped before the runtime so the runtime
    /// drops the receivers in it while it is current.
    ui_inbox: Rc<UiInbox>,
    // Dropped next: effects (holding only a `Weak` to the tree) go before the tree.
    rt: Runtime,
    tree: Rc<RefCell<Tree>>,
    text: TextPainter,
    env: Env,
    viewport: (u32, u32),
    gesture: Arena,
    /// The arena's actions of a pointer event, kept empty between events so that an event
    /// costs no heap operation once the list has room (see [`App::pointer`]).
    gesture_actions: Vec<Action>,
    /// The arena's pending timers.
    gesture_timers: Vec<Timer>,
    /// Arena timers that fired in this frame's tick, for the arena to handle after it.
    gesture_fired: Rc<RefCell<Vec<(TimerKind, u64)>>>,
    /// Boxes from the last paint, in paint order: input hits what the user saw.
    hits: Vec<Hit>,
    /// The tickers' calls of a frame, kept between frames (see `App::run_tickers`).
    ticker_calls: Cell<Vec<TickerCall>>,
    /// The editors' painted geometry of a paint, kept between paints so that publishing it
    /// costs no heap operation (see `App::publish_edit_geometry`).
    edit_geometry: Cell<Vec<(Signal<EditGeometry>, EditGeometry)>>,
    /// The list the next paint fills, then swapped with `hits` (see [`App::frame`]).
    spare_hits: Vec<Hit>,
    /// The paint walk's working lists, kept between paints.
    walk: paint::Walk,
    /// Where each element in `hits` was painted (dp as drawn, and its zoom), built once per
    /// paint, so a pan's every `Move` finds its element without a scan.
    placements: FxHashMap<ElementId, Placement>,
    /// Where each element on the current gesture's hit path was painted at its `Down`: taps and
    /// long presses are local to these.
    down_placements: FxHashMap<ElementId, Placement>,
    /// Owns the env signals. The view is built in a child scope, so user code that disposes
    /// the view's scope cannot take the env with it.
    _env_scope: Scope,
    /// Sticky: some flush since the last reported frame was capped.
    capped: Cell<bool>,
    /// The last layout was cut off with frame signals that still differ: the next frame
    /// publishes them, and one is wanted for that (see `App::layout_and_publish`).
    frames_unpublished: bool,
    /// The frames in a row that went on with a cut layout, at most `MAX_CONTINUED_FRAMES`
    /// (`layout_rounds.rs`). It has a meaning only while `frames_unpublished` is set: a frame
    /// that starts without it and lays out sets the count to 0.
    continued_frames: u8,
    /// What the keyboard was told about the focus. Borrowed only briefly, never while user
    /// code runs.
    ime: RefCell<ImeState>,
    /// What the last reveal check saw (see [`BuildCx::on_reveal`]).
    reveal: RefCell<RevealState>,
    /// The last input was a key the app took, not a touch or an accessibility action: the
    /// focused element shows its focus ring (see [`Semantics::focus_ring`](crate::Semantics)).
    key_mode: Cell<bool>,
    /// A focus move put off by a page, finished after the next paint (see `App::key_event`).
    pending_step: Cell<Option<PendingStep>>,
    /// The accessibility tree's node ids (see [`App::accessibility_tree`]).
    a11y_ids: A11yIds,
    /// The toolkit name accessibility services are told (see [`App::set_toolkit_name`]).
    toolkit_name: &'static str,
    /// The text runs of each text input as the last tree build gave them, which a service's
    /// text positions name.
    a11y_texts: FxHashMap<ElementId, BuiltText>,
    /// Each text input's value and runs from the last tree, reused while unchanged (see
    /// [`FieldText::of`]); entries for inputs the last tree did not have are dropped.
    a11y_cache: RefCell<FxHashMap<ElementId, CachedText>>,
    /// Revealed secrets are masked in the tree too (see [`App::mask_revealed_secrets`]).
    a11y_mask_revealed: bool,
    /// A clone of the runtime's "reveal again" request (see [`reveal_focus_again`]).
    reveal_again: Rc<RevealAgain>,
    /// A clone of the runtime's [announcements](crate::announce) waiting for the next tree.
    announcer: Rc<Announcer>,
    /// A clone of the runtime's warnings (see [`App::take_warnings`]).
    warnings: Rc<Warnings>,
    /// A scene a renderer gave back, emptied, for the next frame to fill (see
    /// [`App::recycle_scene`]).
    spare_scene: Option<Scene>,
    /// How many instances of each kind the last frame drew ([`Scene::instance_counts`]).
    last_drawn: [usize; INSTANCE_KINDS],
    /// A clone of the runtime's [`wipe_sensitive`] request.
    wipe_asked: Rc<WipeAsked>,
    /// A wipe asked the host for a renderer purge (see [`App::take_purge_request`]).
    purge_asked: bool,
    /// A wipe ran and no frame has been painted since: a scene the renderer gives back was
    /// drawn before it, so it is overwritten, not only emptied (see [`App::recycle_scene`]).
    wiped_since_paint: bool,
    redraw: after_paint::Redraw,
    /// The kept hit path of scroll input and the trackpad scroll in progress (see
    /// [`App::scroll_input`]).
    scroll: ScrollRouting,
    /// The hit path under the pointer that is not pressed, and the hovered element (see
    /// [`App::hover`]).
    hover: HoverState,
    /// The press of a button other than the primary one (see [`App::pointer`]).
    buttons: PointerButtons,
    /// The image cache, with the ports the host installed (see [`App::set_image_decoder`]).
    images: crate::image::cache::ImageCache,
    /// What keys do in a field on the host's platform (see [`App::set_field_key_rules`]).
    field_key_rules: FieldKeyRules,
    /// The host's last [`App::set_active`], true at start: the lifecycle on the return to the
    /// foreground, which `Env::lifecycle` cannot hold while it reads `Background`.
    active: bool,
    /// A frame draws new glyphs only up to a budget (see [`App::set_first_draws_bounded`]).
    first_draws_bounded: bool,
    /// The working lists of [`App::autofill_fields`]: element ids only.
    autofill_lists: autofill::Lists,
}

/// The [`reveal_focus_again`] request, kept in the runtime so a handler can make it.
#[derive(Default)]
struct RevealAgain(Cell<bool>);

/// Asks the app to reveal the focused element again after the next paint, as if the focus had
/// just moved to it: its nearest [`on_reveal`](BuildCx::on_reveal) ancestor is asked to show
/// the caret (or the element's box) where that paint puts it. For a scroller that refused a
/// reveal while the user dragged it: at the release it asks for one now, for wherever the
/// field is by then. A frame is wanted for it. Nothing happens without a focused element under
/// an `on_reveal` ancestor.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn reveal_focus_again() {
    extension::<RevealAgain>().0.set(true);
}

/// What a key did (see [`App::key_event`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Routed {
    Unhandled,
    /// A field took it as an edit (a caret move included): key mode stays as it was.
    Edited,
    /// It moved the focus, paged, or clicked: key mode.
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

/// One move of the keyboard focus.
#[derive(Clone, Copy)]
struct Move {
    forward: bool,
    /// The axis an arrow moves along; `None` (Tab) for either. Only a scroller along it pages.
    axis: Option<Axis>,
    /// Only text inputs (a soft keyboard's Tab).
    inputs_only: bool,
}

/// A focus move a page put off until the next paint shows what the page brought in.
#[derive(Clone, Copy)]
struct PendingStep {
    scroller: ElementId,
    /// The focus when it paged.
    from: Option<ElementId>,
    forward: bool,
    inputs_only: bool,
}

/// What the last reveal check saw for the focused element, to tell what changed since.
#[derive(Default)]
struct RevealState {
    /// The focused element then (a field, or any other).
    field: Option<ElementId>,
    /// Its nearest `on_reveal` ancestor then, and that ancestor's length along its axis (dp).
    target: Option<ElementId>,
    length: f32,
    /// A field's buffer's revision and selection then.
    seen: Option<(u64, Range<usize>)>,
    /// The last reveal used a culled editable's whole box: ask again after the next paint,
    /// which gets a frame of its own, unless something else moved the `target` by then. Holds
    /// `target`'s transform after that reveal, to tell.
    retry: Option<Transform>,
}

/// A reveal to ask for: `(top, bottom)` in `target`'s local dp along its axis.
struct RevealRequest {
    target: ElementId,
    length: f32,
    top: f32,
    bottom: f32,
    /// The caret came from this frame's paint (not the culled editable's whole box).
    painted: bool,
    /// `target`'s transform now.
    transform: Transform,
}

/// Keeps [`Env::dark`] at `dark_override.unwrap_or(system_dark)` once either has left its
/// start value (`None`, false): from the first run that sees `dark_override` set or
/// `system_dark` true, for as long as the app lives. Until then a direct write of `dark` (in
/// [`App::update`] or a handler) stands. It reads `dark` too, so a direct write after that is
/// undone in the same flush: the rerun finds the value it wants and stops. The repaint a
/// change of `dark` needs is [`App::flush`]'s.
fn follow_theme(env: Env) {
    keep_effective(env.dark, env.system_dark, env.dark_override);
}

/// Keeps [`Env::reduce_motion`] at `reduce_motion_override.unwrap_or(system_reduce_motion)`,
/// on the same terms as [`follow_theme`]: a write of the effective value is only written when
/// it differs, so what reads it runs once per change.
fn follow_reduce_motion(env: Env) {
    keep_effective(
        env.reduce_motion,
        env.system_reduce_motion,
        env.reduce_motion_override,
    );
}

/// The effect behind [`follow_theme`] and [`follow_reduce_motion`]: `effective` becomes
/// `chosen.unwrap_or(system)` once either input has left its start value (`None`, false).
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
    /// Builds the tree from `root()`'s view. `root` and the view's build run in a view scope
    /// (`Scope::current()` there), a child of the private scope that owns the env signals; both
    /// live as long as the app unless user code disposes the view scope, which removes the view.
    pub fn new<V: View>(text: TextPainter, root: impl FnOnce() -> V) -> App {
        App::with_host_values(text, HostValues::new(), root)
    }

    /// The body of [`App::with_host_values`]: [`App::new`]'s build, with `values` kept before
    /// the root's.
    fn build_with_values<V: View>(
        text: TextPainter,
        values: HostValues,
        root: impl FnOnce() -> V,
    ) -> App {
        let rt = Runtime::new();
        // First, so the view's build can make calls, and on the UI thread, which the bridge
        // records.
        let plugins = rt.enter(plugin_ui);
        // Before the root's build, which may read them.
        rt.enter(|| crate::host_values::store(values));
        let tree = Rc::new(RefCell::new(Tree::new()));
        let (env_scope, env, root_id) = rt.enter(|| build_env_and_root(&tree, root));
        {
            let mut t = tree.borrow_mut();
            t.root = t.elements.contains(root_id).then_some(root_id);
        }
        let clock = rt.enter(clock);
        // Made now, not on its first read: that read may be a canvas's paint callback, which
        // may only read (see `BuildCx::canvas`). Every other signal a read can reach is made
        // with its owner (the env's above, a widget's in its build).
        rt.enter(frame_time);
        let outbox = rt.enter(outbox);
        let ui_inbox = rt.enter(ui_inbox);
        let flings = rt.enter(host_flings);
        let reveal_again = rt.enter(extension::<RevealAgain>);
        let announcer = rt.enter(announcer);
        let warnings = rt.enter(warnings);
        // Made now, so that the request a handler makes allocates nothing.
        let wipe_asked = rt.enter(extension::<WipeAsked>);
        // The image cache's results wake the host through the inbox's wake.
        let images =
            crate::image::cache::ImageCache::new(std::sync::Arc::downgrade(&ui_inbox.shared));
        let app = App {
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
            redraw: after_paint::Redraw::No,
            scroll: ScrollRouting::default(),
            hover: HoverState::default(),
            buttons: PointerButtons::default(),
            images,
            field_key_rules: FieldKeyRules::new(),
            active: true,
            first_draws_bounded: false,
            autofill_lists: autofill::Lists::default(),
        };
        app.flush();
        app
    }

    /// Runs queued effects, then tells the keyboard what changed for the focus (see
    /// [`Env::focus`]) and points the focus ring. A panicking effect's panic is re-raised after
    /// the others ran.
    fn flush(&self) {
        let env = self.env;
        let dark = self.rt.enter(|| env.dark.get_untracked());
        self.flush_from(dark);
    }

    /// [`App::flush`] after user code that ran in `catch_unwind`, then `ran`'s value, or the
    /// first panic re-raised: `ran`'s, which came before the flush, else an effect's. When both
    /// panicked, the flush's payload is dropped safely.
    fn flush_then_finish<R>(&self, ran: std::thread::Result<R>) -> R {
        let flushed = catch_unwind(AssertUnwindSafe(|| self.flush()));
        match (ran, flushed) {
            (Ok(value), Ok(())) => value,
            (Ok(value), Err(panic)) => {
                drop(value);
                resume_unwind(panic)
            }
            (Err(panic), flushed) => {
                if let Err(later) = flushed {
                    drop_panic_payload(later);
                }
                resume_unwind(panic)
            }
        }
    }

    /// [`App::flush`], repainting when [`Env::dark`] ends up other than `dark_before`: the
    /// default clear color follows it even when no binding reads it. A write the flush undid
    /// (see [`follow_theme`]) is no change, so it asks for no frame.
    fn flush_from(&self, dark_before: bool) {
        // An effect's panic is re-raised only after this check, so a `dark` change that
        // landed in the same flush still repaints the clear color.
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
            // A capped flush (effects that keep re-scheduling each other) dropped its leftover
            // work; the tree stays consistent with what did run. The next frame reports it.
            if self.rt.flush().capped {
                self.capped.set(true);
            }
            if round == FOCUS_ROUNDS {
                break;
            }
            match self.sync_input() {
                Synced::Nothing => break,
                // What a request falls back to may ask again, after the effects it woke.
                Synced::FellBack if tries < MAX_FOCUS_TRIES => tries += 1,
                Synced::FellBack | Synced::Wrote => round += 1,
            }
        }
        self.sync_cut();
        self.sync_ring();
    }

    /// Points the paint's focus ring at the focused element while the last input was a key
    /// and its [semantics](crate::Semantics::focus_ring) want one and are not
    /// [disabled](crate::Semantics::disabled), in its visual's ring
    /// colour (black, or white when dark, without one), as Android shows focus only in its
    /// keyboard ("non-touch") mode. A change repaints; the accessibility tree does not see it.
    fn sync_ring(&self) {
        let env = self.env;
        let (focus, dark) = self
            .rt
            .enter(|| (env.focus.get_untracked(), env.dark.get_untracked()));
        let mut tree = self.tree.borrow_mut();
        let ring = focus.filter(|_| self.key_mode.get()).and_then(|e| {
            let el = tree.elements.get(e)?;
            // Unbound semantics are the defaults, which want a ring. A disabled element is
            // out of the focus order, so it shows none even while the focus stays on it.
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

    /// Runs `f` inside the app's runtime, then flushes, so its signal writes reach the tree
    /// before the next frame. This is how the host pushes values into the UI (for example a
    /// frame-stats line in a signal). Whatever the bindings change is marked dirty: call
    /// [`App::frame`] afterwards as usual.
    ///
    /// # Panics
    ///
    /// When `f` panics, or re-raises the first panic of an effect the flush ran.
    pub fn update<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.run_then_wipe(|app| {
            let r = app.rt.enter(f);
            app.flush();
            r
        })
    }

    /// `e`'s box from the last layout, in dp, relative to its parent's border box. `None` once
    /// `e` was removed. Before the first frame it is all zeros.
    pub fn layout_of(&self, e: ElementId) -> Option<LayoutFrame> {
        let tree = self.tree.borrow();
        tree.elements.get(e).map(|el| tree.layout.frame(el.node))
    }

    /// Handles one pointer event (physical px). Returns true when a frame is wanted.
    ///
    /// Only the first pointer counts; others are ignored until it lifts. `Down` hits the last
    /// painted element under it, and every recognizer on the path from there up to the root
    /// joins the gesture arena (see [`BuildCx::on_pan`], [`BuildCx::on_long_press`] and
    /// [`BuildCx::set_scrollable`]). The press goes to the nearest element on that path with a tap
    /// or press handler, so a tap on a button's label presses the button. When nothing on the
    /// path has a handler, nothing is pressed: an element painted on top blocks the ones below
    /// it, handlers or not, unless its box [passes input through](BuildCx::bind_pass_through).
    /// Moving beyond 8 dp, or `Cancel`, releases it without a tap; `Up` within the slop
    /// releases it and taps. A pan that claims the drag, or a long press,
    /// releases it without a tap too. A touch an [`on_down`](BuildCx::on_down) swallowed
    /// presses nothing; the elements that swallowed it hear its end through
    /// [`BuildCx::on_down_and_end`] unless their own pan takes it. An element removed during
    /// its gesture drops out with no call. Handler panics propagate (the handler is kept). Hit testing ignores
    /// opacity: an element with opacity 0 is still pressed.
    ///
    /// Positions given to handlers are in the element's local dp: a tap's and a long press's
    /// from where the element was painted when the pointer went down, a pan's from where it
    /// was painted last.
    ///
    /// Timers set by the handlers count from the event's time when it is from 10 s before to a
    /// day after the latest time the app knows (an idle app draws no frames, so a real event can
    /// be far ahead); otherwise (a reset or broken clock) from the next frame.
    ///
    /// A handler that panics does not stop the gesture: the calls after it in the same event
    /// still run (a pan that claims still gets `Start` when the rejected press's
    /// `on_press_change(false)` panics), then the flush runs, then the first panic is re-raised (an
    /// effect's panic in that flush goes on only when no handler panicked).
    ///
    /// A `Cancel` ends only the gesture of the pointer with its id; [`PointerEvent::cancel`]
    /// ends any. Hosts must send [`PointerEvent::cancel`] when the app pauses, loses focus or
    /// loses its surface, and for a cancel of the whole touch stream (Android's
    /// `ACTION_CANCEL`): a press left open stays pressed.
    ///
    /// The gesture wants frames only after a move until the next frame shows it: a finger
    /// resting on a press, a pan or a long-press drag wants none. A press inside a scrollable
    /// that waits to show wants none either: [`App::next_deadline_ns`] reports the end of its
    /// delay for the host to wake at, and that frame shows the press.
    ///
    /// A `Down` ends key mode (see [`App::key_event`]): the focus ring hides, the focus stays.
    ///
    /// **Buttons.** All of the above is the primary button's ([`PointerButton::Primary`], also
    /// a finger's and a pen's). The button is read on `Down` and `Up` only: a `Move` is the
    /// gesture's whatever it names, and a `Cancel` ends the press of any button. The others
    /// enter no gesture, call no [`on_down`](BuildCx::on_down), and leave the focus, key mode
    /// and the hovered element as they are; a press of one between two taps makes the second tap
    /// a first one:
    ///
    /// - a **secondary** press is written to [`Env::press`] as a touch's is, so a widget that
    ///   masks or closes on a press elsewhere does; a press and release on one element run its
    ///   [`on_secondary_click_at`](BuildCx::on_secondary_click_at), at the release;
    /// - a **back** press and release call [`App::back`] with [`BackEvent::Invoked`], at the
    ///   release, when [`App::can_go_back`] is true, and nothing otherwise;
    /// - a **middle** and a **forward** press do nothing.
    ///
    /// One press counts at a time. While a primary gesture runs, a press of another button does
    /// nothing, and neither does its release: the gesture goes on, so no menu opens and no
    /// screen goes back under a pointer that is down. A primary press calls off a press of another
    /// button that is down, whose release then does nothing. Of the other buttons the last one
    /// pressed counts, so a release the platform lost blocks nothing.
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
            // Back to touch mode: the focus ring goes at the flush below.
            self.key_mode.set(false);
        }
        // Timers set by the arena and the handlers (and the effects they wake) count from the
        // event.
        let _at = trusted.then(|| self.clock.dispatch_at(e.time_ns));
        let (swallowers, pressed, down_panic) = self.touch_down(e);
        if let Some(pressed) = pressed {
            self.note_press(pressed);
        }
        let mut placements = None;
        // Taken out so `run_gesture` can borrow `self` while it drains the list; put back
        // empty, its room kept.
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
        // The arena's calls run even after an `on_down` panic; of the two, the first goes on.
        let gestured = catch_unwind(AssertUnwindSafe(|| self.run_gesture(&mut actions)));
        self.gesture_actions = actions;
        let mut first = down_panic;
        if let Err(p) = gestured {
            keep_first_panic(&mut first, p);
        }
        // The effects the other handlers woke run before the first panic goes on.
        self.finish_then_wipe(first.map_or(Ok(()), Err));
        self.wants_frame()
    }

    /// Writes `pressed` to [`Env::press`], on every call (an equal value too), so a binding
    /// that reads it sees each press.
    fn note_press(&self, pressed: Option<ElementId>) {
        let press = self.env.press;
        self.rt.enter(|| press.set(pressed));
    }

    /// For a `Down` the arena takes, calls the [`on_down`](BuildCx::on_down) handlers on the
    /// hit path, innermost first. Returns the elements whose handler swallowed the touch
    /// (innermost first; empty when none did, or for no such `Down`), what the touch presses
    /// (`Some(None)` when it hit nothing; `None` for no such `Down`) for [`Env::press`], and the
    /// first panic (every handler runs regardless; a panicking one swallows nothing).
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
                .filter(|&id| tree.elements.get(id).is_some_and(|el| el.on_down.is_some()))
                .collect();
            (targets, pressed)
        };
        let mut panic = None;
        // The handlers' list becomes the swallowers' list: no second allocation per `Down`.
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
        // Only a list that holds a swallower goes on with the gesture: an empty one is freed
        // with its `Down`, so a touch nothing swallowed keeps no room.
        let swallowers = if targets.is_empty() {
            Vec::new()
        } else {
            targets
        };
        (swallowers, Some(pressed), panic)
    }

    /// Hands the arena timers that fired in this frame's tick to the arena.
    ///
    /// A handler's panic does not drop the timers after it (a press delay or a long press would
    /// be lost): each timer runs in its own `catch_unwind`, and the first panic is re-raised
    /// after the last.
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

    /// Runs the arena's actions in order, with no borrow held while handlers run.
    ///
    /// The arena has already moved on when they run (a rejected press is forgotten, a claiming
    /// pan has won), so a panicking handler must not swallow the calls after it: a pan would
    /// miss its `Start`, or a press its release. Every action runs; the first panic is
    /// re-raised after the last. `actions` is left empty, its room kept.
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
                // The press delay changes nothing on screen before it fires: no frame lead, so
                // a finger held still draws nothing until the frame that shows the press.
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

    /// Whether `e`'s activation handlers may run now (see [`BuildCx::bind_enabled`]).
    fn activation_open(&self, e: ElementId) -> bool {
        self.rt.enter(|| activation::activation_open(&self.tree, e))
    }

    /// `at` (absolute dp) in `e`'s local dp, from where `e` was painted at the gesture's `Down`.
    /// `None` when `e` has no placement (see [`local`]).
    fn local_at_down(&self, e: ElementId, at: (f32, f32)) -> Option<(f32, f32)> {
        let placement = self
            .down_placements
            .get(&e)
            .or_else(|| self.placements.get(&e))
            .copied();
        local(at, placement)
    }

    /// `event` with its position in `e`'s local dp, from where `e` was last painted (where it was
    /// at the `Down` when the last paint culled it), and `e`'s zoom. Its distances and velocity
    /// stay as they are, in screen dp. `None` when `e` has no placement (see [`local`]).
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

    /// Calls `e`'s handlers in `first` and `second`, in that order. The second runs even when
    /// the first panics, as every call of one event does; then the first panic is re-raised
    /// (a second one, from the second handler, is dropped: one event raises one panic).
    fn call_both<A, B>(
        &self,
        e: ElementId,
        first: fn(&mut Element) -> &mut Option<A>,
        second: fn(&mut Element) -> &mut Option<B>,
        run_first: impl FnOnce(&mut A),
        run_second: impl FnOnce(&mut B),
    ) {
        let first = catch_unwind(AssertUnwindSafe(|| self.call(e, first, run_first)));
        let second = catch_unwind(AssertUnwindSafe(|| self.call(e, second, run_second)));
        let mut panic = first.err();
        if let Err(p) = second {
            keep_first_panic(&mut panic, p);
        }
        if let Some(p) = panic {
            resume_unwind(p);
        }
    }

    /// Calls `e`'s handler in `slot`, if `e` is alive and has one, with no tree borrow held.
    fn call<H>(
        &self,
        e: ElementId,
        slot: fn(&mut Element) -> &mut Option<H>,
        run: impl FnOnce(&mut H),
    ) {
        self.call_at(e, &|el| Some(slot(el)), run);
    }

    /// [`App::call`] for a slot `e` may not have (an extra action by its index). True when the
    /// handler was there and ran (or panicked: it is put back all the same).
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

    /// Handles one back event: the active back handler ([`BuildCx::on_back`]: the one
    /// registered last on a live element) gets it, and this returns what it returns. False
    /// when there is none: the back is the platform's (on Android the app leaves).
    ///
    /// A `Progress` fraction is clamped to 0..=1; a NaN one is dropped (false). Like
    /// [`App::update`], the effects the handler wakes run before this returns; call
    /// [`App::frame`] afterwards, as anything may have started moving.
    ///
    /// # Panics
    ///
    /// When the handler panics (it is kept), or re-raises the first panic of an effect the
    /// flush ran.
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

    /// Whether a back event now would be handled: the active back handler's `enabled` signal
    /// (see [`BuildCx::on_back`]). False without a handler. The host reads it after every call
    /// that may have changed it, to decide whether back events come to the app at all.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn can_go_back(&self) -> bool {
        let enabled = {
            let mut tree = self.tree.borrow_mut();
            tree.back_target()
                .and_then(|t| tree.elements.get(t))
                .and_then(|el| el.back_enabled)
        };
        enabled.is_some_and(|s| self.rt.enter(|| s.try_get_untracked() == Some(true)))
    }

    /// The gesture wants frames (see [`Arena::active`]).
    fn gesture_active(&self) -> bool {
        let tree = self.tree.borrow();
        self.gesture.active(|id| tree.elements.contains(id))
    }

    fn wants_frame(&self) -> bool {
        self.frames_unpublished || self.wants_frame_otherwise()
    }

    /// A frame is wanted for something other than going on with a layout that was cut off.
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
            || self.images.wants_frame()
            || self.text.owes_glyphs()
    }

    /// The focus moved, since the last reveal check, to an element inside an
    /// [`on_reveal`](BuildCx::on_reveal) element, a reveal was asked for again
    /// ([`reveal_focus_again`]), or a culled field's reveal waits to be retried: the check
    /// runs after a paint, so a frame is wanted for it (see [`App::frame`]), even when
    /// nothing else changed.
    fn reveal_due(&self) -> bool {
        let focus = self.env.focus;
        let Some(focus) = self.rt.enter(|| focus.get_untracked()) else {
            return false;
        };
        // A reveal asked for again, or a retry of a culled field's, waits for a paint: it
        // gets one of its own rather than wait for whatever paints next.
        if self.reveal_again.0.get() || self.reveal.borrow().retry.is_some() {
            return true;
        }
        if self.reveal.borrow().field == Some(focus) {
            return false;
        }
        let tree = self.tree.borrow();
        let mut cur = tree.elements.get(focus).and_then(|el| el.parent);
        // `Tree::set_children` refuses cycles; the bound is a second guard.
        for _ in 0..tree.elements.len() {
            let Some(el) = cur.and_then(|id| tree.elements.get(id)) else {
                break;
            };
            if el.on_reveal.is_some() {
                return true;
            }
            cur = el.parent;
        }
        false
    }

    /// The earliest pending deadline (ns, on the frame clock): an [`after`] timer's, or a
    /// [sleeping](crate::Ticker::sleep) ticker's wake time. Both run only in [`App::frame`]: the
    /// host schedules a frame for this time. A timer due within a frame of the latest known
    /// time already makes frames wanted; a sleeping ticker, and the delay of a press inside a
    /// scrollable, get no such lead, so a frame earlier than their time draws nothing (and
    /// wants no next frame), and the host asks for the deadline again. A timer (or a sleep) set
    /// outside a frame or event waits for the next frame to count from, so it is due at once
    /// (the time of the last frame or event). A frame lost to a panic after
    /// its paint is due again at once, one time.
    pub fn next_deadline_ns(&self) -> Option<i64> {
        self.redraw.due_ns().or(self.clock.next_deadline_ns())
    }

    /// Whether the earliest [sleeping](crate::Ticker::sleep) ticker's wake time is at or before
    /// `now_ns` (on the frame clock): the frame at `now_ns` calls that ticker, which draws
    /// anyway, so a host may add work to such a frame without causing one. The pair of
    /// [`App::next_deadline_ns`], which also counts the timers: an [`after`] timer that is due
    /// draws only when its callback changes something, so a host gives it no such work. False
    /// when no ticker sleeps. A ticker that returns false in that call may draw nothing.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ticker_wake_due(&self, now_ns: i64) -> bool {
        self.clock
            .next_ticker_wake_ns()
            .is_some_and(|wake| wake <= now_ns)
    }

    /// Lays out what changed and paints. `None` when nothing is dirty, the pointer did not move
    /// since the last frame, no animation runs, no ticker was called in it that goes on (a
    /// [sleeping](crate::Ticker::sleep) one woken for its step included) and no timer is due
    /// within a frame (a press waiting to show inside a scrollable only once due). `now_ns` is
    /// the frame time on the host's monotonic clock (the display's vsync time). It becomes the
    /// frame time whichever way it moved: a time that went back, or jumped over 10 s ahead, is a
    /// new base, and this frame steps animations by 0 (keeping the old maximum would freeze
    /// them).
    ///
    /// Before anything else, the frame time is written to [`frame_time`](crate::frame_time),
    /// waiting plugin replies and events are delivered ([`App::deliver_plugin`]), the due
    /// timers fire (earliest first; ones set meanwhile wait for a later frame), the
    /// running animations step to the frame time, and the running [tickers](crate::ticker) are
    /// called; then effects run. A [`wipe_sensitive`] request any of them made, or one that
    /// waits, is done then, before the layout.
    ///
    /// After a layout, the [frame signals](BuildCx::frame_signal) of the elements that moved
    /// are written and their effects run before the paint; when those change the layout, it
    /// is laid out again, up to 3 rounds. A layout that still moves then is painted as it is,
    /// and the next frame goes on with it, for at most 8 frames in a row (see
    /// [`FrameOutput::effects_capped`]).
    ///
    /// After the paint, the [geometry](crate::Editable::geometry) of each editable whose
    /// geometry changed is written and its effects run; what they change waits for the next
    /// frame (`wants_next` says so). Then the focused field's caret, or the box of any other
    /// focused element, is revealed when it needs to be ([`BuildCx::on_reveal`]), which also
    /// shows from the next frame. A move of the focus makes a frame wanted for that.
    ///
    /// # Panics
    ///
    /// Re-raises the first panic of user code the frame ran, in this order: a plugin callback,
    /// listener or `ui_channel` value (after the delivery's flush), a timer callback, a
    /// ticker, a gesture timer's handler, an effect the flush ran, a hover handler (in the look
    /// under the kept pointer: [`App::hover`]). A delivery, timer or ticker
    /// that panics does not stop the frame's other steps: every other due timer fires, animations step, every other
    /// ticker runs (one that panicked stops), the gesture timers that fired run, and the
    /// effects all of them woke are flushed; only then is the first panic re-raised. That
    /// frame draws nothing; the next frame draws as usual, also what a panic after the paint took
    /// ([`App::next_deadline_ns`] asks for it). The other payloads are dropped.
    ///
    /// A layout that had to leave out elements nested more than 256 levels deep queues a
    /// `LayoutTooDeep` warning ([`App::take_warnings`]).
    pub fn frame(&mut self, now_ns: i64) -> Option<FrameOutput> {
        self.clock.begin_frame(now_ns);
        self.redraw.begin();
        // Before the tickers: one following a fling the watchdog drops sees it this frame.
        self.flings.begin_frame(now_ns, &self.outbox);
        // Before the frame time is written: what reads it changes in every frame.
        let only_continues = self.only_continues_layout();
        // Timers set during the frame count from its time.
        let _at = self.clock.dispatch_at(now_ns);
        // The wipe comes before the layout: a timer's lock lays out the lock screen in this frame,
        // from a cleared atlas.
        let ticked = self.run_then_wipe(|app| app.deliver_and_tick(now_ns));
        // A ticker that ran and goes on draws this frame even when it now sleeps (see
        // `Ticker::sleep`): its call moved what is painted. (A value, not state: nothing of it
        // outlives a frame that panics.)
        if !ticked && !self.wants_frame() {
            return None;
        }
        // This frame shows the pointer's moves so far.
        self.gesture.drew();
        self.layout_and_publish(only_continues);
        // Before the paint: pictures decoded since get their slots, so this frame draws them.
        self.images.begin_frame(&self.warnings);
        let env = self.env;
        let dark = self.rt.enter(|| env.dark.get_untracked());
        let mut tree = self.tree.borrow_mut();
        // Known before the paint: the scene drops backgrounds in it with nothing under them.
        let clear = paint::clear_color(&tree, default_clear(dark));
        // A repack during the paint moves glyphs the scene already holds,
        // so paint once more (every glyph the frame's budget had room for is in the atlas by then).
        let text_is_new = std::mem::take(&mut tree.text_renewed);
        self.text
            .begin_frame(match (self.first_draws_bounded, text_is_new) {
                (false, _) => FirstDraws::All,
                (true, true) => FirstDraws::Window,
                (true, false) => FirstDraws::Frame,
            });
        let generation = self.text.atlas_generation();
        // A recycled scene is empty and keeps its memory: a steady frame allocates none.
        let mut scene = self.spare_scene.take().unwrap_or_default();
        let s = tree.scale;
        let surface = (self.viewport.0 as f32 / s, self.viewport.1 as f32 / s);
        // In the runtime: a canvas's paint callback reads signals.
        let text = &mut self.text;
        let (images, warnings) = (&mut self.images, &self.warnings);
        // Into the spare list, swapped with the last paint's below: both keep their room.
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
        let wiped = std::mem::take(&mut self.wiped_since_paint);
        drop(tree);
        // Refilled in place: the map keeps its allocation from frame to frame.
        self.placements.clear();
        std::mem::swap(&mut self.hits, &mut self.spare_hits);
        self.placements
            .extend(self.hits.iter().map(|h| (h.id, h.placement())));
        self.after_paint(now_ns, wiped);
        self.last_drawn = scene.instance_counts();
        self.walk.handed_over();
        Some(FrameOutput {
            scene,
            clear,
            wants_next: self.wants_frame(),
            effects_capped: self.capped.replace(false),
        })
    }

    /// The accessibility tree, built in full from the last paint (see [`App::frame`]): a
    /// window root carrying the viewport scale, and below it every painted element that is
    /// neither [hidden](crate::Semantics::hidden) nor faded fully out (opacity 0), nor under
    /// such an element, with its painted box in dp, the role and properties of its
    /// [`Semantics`](crate::Semantics), and the actions it supports. An element painted outside
    /// its scroll view's clip, or never painted, is absent. `focus` is the
    /// [focused](Env::focus) element's node, or the root.
    ///
    /// A text input's role follows its config's [`InputKind`], its label is its semantics'
    /// label, and its value and selection come from its buffer, with one text run per line of
    /// its editor's last paint (lines scrolled out of the field included). A masked secret (an
    /// unrevealed `Secret` kind, or a secret buffer the kind does not reveal) is a password
    /// input holding one `•` per grapheme, never its text; a revealed one is a plain text input
    /// with its text.
    ///
    /// Node ids stay with their element for as long as it lives, and are never handed out
    /// again after it is removed. The one exception: a text input that turns masked gets new
    /// ids for itself and its runs, so no service is told of its text changing to bullets
    /// (which reports the text it had). Re-masking a revealed field thus gives it fresh node
    /// ids, and no event carries its text; a screen reader's cursor on that field is lost
    /// when the input focus has already left it (while the field keeps the input focus, the
    /// tree's focus moves to its new node). Building costs one pass over the painted
    /// elements: build only when a platform asks or [`App::take_accessibility_change`] says so.
    ///
    /// The [announcements](crate::announce) made since the last build are handed over in this
    /// one: each a live label under the root with the text as its value, no size and no action,
    /// on a node id never used before. Each stays, unchanged, in every build until its time is
    /// over (about a second, counted from the first frame after this build), then the next
    /// build leaves it out and its text is wiped. A platform hands every build to its adapter;
    /// a build for anything else (a test's look at the tree) hands the waiting ones over all
    /// the same ([`AppCounts::pending_announcements`](crate::testing::AppCounts) counts them
    /// without building).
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
        // Their nodes leave the tree with this build: each copy is wiped as it drops.
        drop(gone);
        self.a11y_texts = fields
            .into_iter()
            .map(|(e, f)| (e, f.into_built()))
            .collect();
        update
    }

    /// Tells the app whether an accessibility service is active: a platform turns it on when
    /// its adapter starts (a service asked for a node) and off when accessibility goes off.
    /// Off by default. While it is off, [`announce`](crate::announce) keeps nothing; turning it
    /// off drops (and wipes) the announcements waiting or shown.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_accessibility_active(&mut self, active: bool) {
        let announcer = &self.announcer;
        self.rt.enter(|| announcer.set_active(active));
    }

    /// How many [announcements](crate::announce) wait for the next
    /// [tree build](App::accessibility_tree), which hands them over; it never shows the text.
    /// Always 0 while no accessibility service is active. Read by
    /// [`AppCounts`](crate::testing::AppCounts).
    pub(crate) fn pending_announcements(&self) -> usize {
        self.announcer.pending_len()
    }

    /// Drops (and wipes) every announcement, waiting or shown, for the wipe
    /// ([`App::wipe_sensitive`], [`App::clear_text_caches`]) and the background, so nothing
    /// stale is spoken on return. A shown one's node leaves the tree with the next build (a
    /// routine change).
    fn drop_announcements(&mut self) {
        let announcer = &self.announcer;
        if self.rt.enter(|| announcer.clear()) {
            self.tree.borrow_mut().a11y_dirty = true;
        }
    }

    /// What each painted text input with a live buffer shows accessibility services. Configs
    /// are user code: they run here, with no tree borrow held.
    fn a11y_fields(&self) -> FxHashMap<ElementId, FieldText> {
        // One pass over the paint: each element's first box, and the text inputs among them.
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
            let config = self.rt.enter(|| untrack(|| (input.config)()));
            let (kind, read_only) = (self.a11y_kind(config.kind), config.read_only);
            let editor = input.editable.id();
            let editor_hit = painted.get(&editor).copied();
            let buffer = input.buffer;
            // Taken out while the config and the buffer run (user code), put back after.
            let mut cached = self.a11y_cache.borrow_mut().remove(&id);
            let text = self.rt.enter(|| {
                untrack(|| {
                    // The config may have done anything, so the buffer may be gone by now.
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
        // Inputs no longer painted, or whose buffer is gone, are forgotten.
        *self.a11y_cache.borrow_mut() = kept;
        fields
    }

    /// Whether the [accessibility tree](App::accessibility_tree) differs from the one
    /// reported before, and takes that change: true once per change, as soon as the last paint
    /// shows it. A change of semantics, focus, a text input's kind or text alone needs no frame
    /// and is reported at once (a text change that relayouts waits for its paint); a change of
    /// layout, text, scroll position, clip, a shadow's reach, an opacity to or from 0, a
    /// transform, or an editor's selection waits for the frame that paints it. A repaint a
    /// service cannot see is no change: colours (a shadow's too), borders, radii, other
    /// opacities or a caret blink, so a blinking caret, a fade or a colour animation never
    /// rebuilds the tree. A transform (a translation or a scale) moves the boxes a service
    /// reads, so a frame of motion that changes one is a change, and the tree is rebuilt for
    /// that frame.
    ///
    /// Taking a change takes its urgency too (see [`App::accessibility_urgency`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_accessibility_change(&mut self) -> bool {
        // A new announcement, or a shown one whose time is over.
        let announcing = self.announcer.has_pending() || self.announcer.has_expired();
        let mut tree = self.tree.borrow_mut();
        let current = !tree.layout_dirty && !tree.paint_dirty;
        // Both taken: a change of the tree and the announcements go out in one build.
        let changed = current && (std::mem::take(&mut tree.a11y_dirty) | announcing);
        if changed {
            tree.a11y_urgent = false;
        }
        changed
    }

    /// The change [`App::take_accessibility_change`] would report, without taking it, and how soon
    /// a service must hear of it. [`Urgent`](AccessibilityChange::Urgent) when, since the
    /// last change was taken, the focus moved, a text input's text or kind or an editor's
    /// selection changed, a [live](crate::LiveRegion) element's semantics changed, an
    /// [accessibility action](App::accessibility_action) ran (what it did, painted or not), or
    /// something was [announced](crate::announce); [`Routine`](AccessibilityChange::Routine)
    /// for any other change. A platform may hold a routine change back for a while (Android
    /// sends one update per 100 ms while things move) and send it later by taking it then; an
    /// announcement made meanwhile takes it along. Like any change, an announcement waits for
    /// a paint that is due, so it goes out with what that paint shows. A shown announcement
    /// whose time is over is a routine change (its node leaves the tree).
    ///
    /// An action that changed nothing a service sees leaves its urgency for the next change,
    /// which is then sent at once too: one update early, never one late.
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
    /// [tree](App::accessibility_tree). True when something ran; the effects it woke have run
    /// by then, as after a tap (call [`App::frame`] afterwards).
    ///
    /// `Click` and `Focus` reach what the tree offers them on: an element with
    /// [`on_activate`](BuildCx::on_activate) or a tap handler, or a text input with a live
    /// buffer, that is not [disabled](crate::Semantics::disabled). `Focus` also reaches an
    /// [adjustable](BuildCx::on_adjust) element that is not disabled.
    ///
    /// - **`Click`** runs the element's `on_activate`. Without one, a text input takes the
    ///   focus as `Focus` does (its caret stays where it was), and any other element gets its
    ///   tap handlers, at the middle of its painted box. On an
    ///   [extra action](BuildCx::accessibility_action)'s button it runs that action. Either way
    ///   it sets [`Env::press`] to the element first, as a touch on it would.
    /// - **`Focus`** moves [`Env::focus`] to the element. A text input starts the keyboard
    ///   (`StartInput`, then `ShowKeyboard`), or shows it again when it had the focus already; a
    ///   [read-only](InputConfig::read_only) one starts and shows none.
    /// - **`ScrollUp`/`ScrollLeft`** and **`ScrollDown`/`ScrollRight`** page the nearest
    ///   [`on_scroll_page`](BuildCx::on_scroll_page) scroller, the element or an ancestor,
    ///   [back](ScrollStep::Back) or [forward](ScrollStep::Forward); true only when it moved.
    ///   The unit must be a page (or not given). AccessKit adapters drop this result: a
    ///   service learns of an end from the [position](BuildCx::bind_scroll_position) in the tree.
    /// - **`Increment`**, **`Decrement`** and **`SetValue`** reach what the tree offers them
    ///   on: an [adjustable](BuildCx::on_adjust) element with a usable
    ///   [range](crate::Semantics::range) that is not disabled. `Increment` and `Decrement`
    ///   (with no data) call its handler with [`Adjust::Increment`](crate::Adjust::Increment)
    ///   and [`Adjust::Decrement`](crate::Adjust::Decrement); `SetValue` with a number calls it
    ///   with [`Adjust::Set`](crate::Adjust::Set) of the number clamped into the range. None of
    ///   them moves the focus.
    /// - **`Expand`** and **`Collapse`** reach what the tree offers them on: a
    ///   [disclosure](crate::Semantics::expanded) that is not disabled and has something a click
    ///   runs, Expand while it is closed and Collapse while it is open. Each runs what `Click`
    ///   runs, which toggles it.
    /// - **`SetTextSelection`** on a text input selects between its two ends, positions in
    ///   text runs of that input in the last tree, mapped to bytes by those runs (a masked
    ///   secret's bullets map to its graphemes). An index past a run's end is the run's end.
    ///
    /// An action that ran ends key mode (see [`App::key_event`]), as a touch does: the focus ring
    /// hides.
    ///
    /// Refused (false, nothing changes): a target outside the last tree (never built, or
    /// culled or hidden in it), on an element removed since, or no longer shown (culled,
    /// hidden or faded out since); another tree; any action on a disabled element's node or on
    /// one of its extra actions (or a page of a disabled scroller); a `Click` or `Focus` on what
    /// is neither clickable nor focusable, or a text input whose buffer is gone; an
    /// `Expand` or `Collapse` on what opens nothing or is already in that state; an
    /// `Increment`, `Decrement` or `SetValue` on an element with no adjust handler or no usable
    /// range, or while its [enabled value](BuildCx::bind_enabled) reads false; a `SetValue`
    /// whose number is not finite (NaN or an infinity); any other action, or data that does
    /// not fit it; a selection whose text changed since the tree was built.
    ///
    /// # Panics
    ///
    /// When the handler panics (it is kept), or re-raises the first panic of an effect the
    /// flush ran.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn accessibility_action(&mut self, req: accesskit::ActionRequest) -> bool {
        self.run_then_wipe(|app| app.run_accessibility_action(req))
    }

    /// [`App::accessibility_action`], but for the wipe a panicking handler asked for.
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
            // What the tree offers: see `accessibility::focusable` and `accessibility::scroll_stops`.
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
                    &|el| el.a11y_actions.get_mut(index).map(|a| &mut a.run),
                    |h| h(),
                )
            }
            (A::Focus, Part::Element, None) => {
                self.a11y_focus(e);
                true
            }
            // Offered by `accessibility::expand_action`, so a stale request is refused.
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
            // What the action did reaches the service at once (see `Tree::a11y_urgent`).
            self.tree.borrow_mut().a11y_urgent = true;
            // A service's action is no key: back to touch mode, so the focus ring goes.
            self.key_mode.set(false);
            self.flush_then_wipe();
        }
        ran
    }

    /// The element and part `req` aims at, or `None` when it is refused before its kind is
    /// looked at (see [`App::accessibility_action`]): another tree, a node not in the last
    /// tree, an element no longer shown, or a disabled one.
    fn a11y_target(&self, req: &accesskit::ActionRequest) -> Option<(ElementId, Part)> {
        if req.target_tree != accesskit::TreeId::ROOT {
            return None;
        }
        let (e, part) = self.a11y_ids.built(req.target_node)?;
        if !accessibility::shown(&self.tree.borrow(), &self.hits, e) {
            return None;
        }
        // A disabled element offers nothing: neither its own node nor its extra actions'.
        if self
            .tree
            .borrow()
            .elements
            .get(e)
            .is_some_and(accessibility::disabled)
        {
            return None;
        }
        Some((e, part))
    }

    /// Whether a service may click and focus `e` (see `accessibility::focusable`).
    fn a11y_focusable(&self, e: ElementId) -> bool {
        let input_alive = self.input_of(e).is_some();
        let tree = self.tree.borrow();
        tree.elements
            .get(e)
            .is_some_and(|el| accessibility::focusable(el, input_alive))
    }

    /// Whether a service may focus `e`: it is [focusable](accessibility::focusable) or
    /// [adjustable](accessibility::adjustable), or a scroller that is a focus stop of its own
    /// (see `accessibility::scroll_stops`).
    fn a11y_takes_focus(&self, e: ElementId) -> bool {
        let adjustable = self
            .tree
            .borrow()
            .elements
            .get(e)
            .is_some_and(accessibility::adjustable);
        if adjustable || self.a11y_focusable(e) {
            return true;
        }
        let tree = self.tree.borrow();
        let alive = |e| self.input_of(e).is_some();
        accessibility::scroll_stops(&tree, &self.hits, &alive).contains(&e)
    }

    /// An accessibility click on `e` (see [`App::accessibility_action`]), which is
    /// [focusable](accessibility::focusable); none while its [enabled value](BuildCx::bind_enabled) is
    /// false.
    fn a11y_click(&self, e: ElementId) -> bool {
        if !self.activation_open(e) {
            return false;
        }
        if self.call_at(e, &|el| Some(activate_slot(el)), |h| h()) {
            return true;
        }
        let (input, tap) = {
            let tree = self.tree.borrow();
            let Some(el) = tree.elements.get(e) else {
                return false;
            };
            (
                el.text_input.is_some(),
                el.on_tap.is_some() || el.on_tap_at.is_some(),
            )
        };
        // A tap on a field puts the caret under the finger; a click has no finger, so it
        // only focuses.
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
        // The middle of what shows of it, in its local dp.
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

    /// Focuses `e`, then flushes, as a tap on a field does. A text input that the keyboard is
    /// then started for also asks to show it, in case the user had closed it.
    fn a11y_focus(&self, e: ElementId) {
        let focus = self.env.focus;
        self.rt.enter(|| focus.set(Some(e)));
        self.flush();
        if self.keyboard_wanted(e) {
            self.outbox.push(PlatformRequest::ShowKeyboard);
        }
    }

    /// Pages the nearest scroller from `e` up; true when it moved. A page that moved is a
    /// press on the scroller ([`Env::press`]), as the `Down` of a finger's scroll is.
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

    /// The nearest [`on_scroll_page`](BuildCx::on_scroll_page) scroller from `e` up, `e`
    /// included, that scrolls along `axis` (any, for `None`): one along the other axis is
    /// passed by, disabled or not. `None` without one, or when the first one along `axis` is
    /// disabled: it offers no page then.
    fn scroller_of(&self, e: ElementId, axis: Option<Axis>) -> Option<ElementId> {
        let tree = self.tree.borrow();
        let mut cur = Some(e);
        let mut steps = 0;
        loop {
            let el = cur.and_then(|id| tree.elements.get(id))?;
            // One along the other axis is passed by, disabled or not.
            if el.on_scroll_page.is_some()
                && axis.is_none_or(|a| a == accessibility::scroll_axis(el))
            {
                return cur.filter(|_| !accessibility::disabled(el));
            }
            cur = el.parent;
            // `Tree::set_children` refuses cycles; the bound is a second guard.
            steps += 1;
            if steps > tree.elements.len() {
                return None;
            }
        }
    }

    /// Selects in the text input `e` between the ends of `selection`, by the runs of the last
    /// tree; false when they do not fit (see [`accessibility::selection_bytes`]).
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
        // A byte inside a long grapheme (cut into chars while it shows) floors to its start.
        self.rt.enter(|| buffer.update(|b| b.select(anchor, focus)));
        true
    }

    /// The frame's steps before the layout: [`App::tick`], the gesture timers that fired, then
    /// the flush. True when a ticker was called and goes on.
    ///
    /// A panic in the tick or a gesture handler strands no work: the other steps still run and
    /// the flush runs after them, then the first panic is re-raised, so the frame draws
    /// nothing (see [`App::frame`]).
    /// [`App::deliver_plugin`], then [`App::tick_and_flush`], each under its own catch, so a
    /// delivery's panic does not stop the frame's timers, tickers and gesture timers. The first
    /// panic (the delivery's, else the tick's) is re-raised after both ran.
    fn deliver_and_tick(&mut self, now: i64) -> bool {
        let delivered = catch_unwind(AssertUnwindSafe(|| {
            self.deliver_plugin();
        }));
        let ticked = catch_unwind(AssertUnwindSafe(|| self.tick_and_flush(now)));
        match (delivered, ticked) {
            (Err(panic), later) => {
                if let Err(later) = later {
                    drop_panic_payload(later);
                }
                resume_unwind(panic)
            }
            (Ok(()), Err(panic)) => resume_unwind(panic),
            (Ok(()), Ok(ticked)) => ticked,
        }
    }

    fn tick_and_flush(&mut self, now: i64) -> bool {
        let ticked = self.tick(now);
        let gestured = catch_unwind(AssertUnwindSafe(|| self.gesture_timers_fired()));
        let ran = match (ticked, gestured) {
            (Ok(ticked), Ok(())) => Ok(ticked),
            (Ok(_), Err(panic)) => Err(panic),
            (Err(panic), later) => {
                if let Err(later) = later {
                    drop_panic_payload(later);
                }
                Err(panic)
            }
        };
        self.flush_then_finish(ran)
    }

    /// Steps the clock to `now`: the frame-time signal, due timers, animations and tickers.
    /// `Ok(true)` when a ticker was called and goes on. A timer or ticker that panics does not
    /// stop the others; the first panic is returned once all ran.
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
                    // An animation whose signal went first is skipped.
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

    /// Calls the running [tickers](crate::ticker), each with no borrow held. One that returns
    /// false or panics stops; the first panic is re-raised after the others ran. True when a
    /// call returned true (its ticker goes on).
    fn run_tickers(&self, now: i64) -> bool {
        // Taken for the frame (a ticker cannot start a frame from inside one) and put back.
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
            // `call` (maybe the last handle on a disposed ticker's closure) drops here, with
            // no borrow held.
        }
        self.ticker_calls.set(calls);
        if let Some(p) = panic {
            resume_unwind(p);
        }
        kept
    }

    /// Writes the editables' geometry signals that differ from their last paint, then flushes
    /// what they drive.
    fn publish_edit_geometry(&self) {
        // A kept list, emptied and refilled: no heap operation once it has room for every
        // editor (guideline 47).
        let mut pending = self.edit_geometry.take();
        editable::painted_geometry(&mut self.tree.borrow_mut(), &mut pending);
        // No tree borrow is held here: `set` only queues effects, which run at the flush.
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

    /// After a paint: asks the focused field's nearest `on_reveal` ancestor to show its caret
    /// when the focus moved to it, its buffer changed, or that ancestor got shorter (see
    /// [`BuildCx::on_reveal`]), then flushes what the handler changed. Any other focused
    /// element gets its whole box shown, when the focus moved to it or that ancestor changed
    /// or got shorter. Either is asked for again on a [`reveal_focus_again`] request. Without
    /// `ask`, it only notes what it sees as revealed, asking nothing (and drops that request:
    /// a page moved away on purpose).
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
        // A retry is dropped once something else (a jump, the user's drag) moved the target
        // since: it would undo that move.
        let retry = state
            .retry
            .is_some_and(|t| state.target == Some(r.target) && t == r.transform);
        let due = again
            || retry
            || state.field != Some(field)
            || state.target != Some(r.target)
            || state.seen.as_ref() != Some(&seen)
            || r.length < state.length - FRAME_EPSILON_DP;
        // Once: a retry that is still culled does not ask a third time.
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

    /// The room [`BuildCx::bind_reveal_below`] adds below `field`'s caret: 0 without one, and for a
    /// negative or non-finite value. The value is cloned out of the tree and read with no
    /// borrow held, untracked.
    fn reveal_below_of(&self, field: ElementId) -> f32 {
        let below = {
            let tree = self.tree.borrow();
            tree.elements
                .get(field)
                .and_then(|e| e.reveal_below.clone())
        };
        let Some(below) = below else {
            return 0.0;
        };
        let v = self.rt.enter(|| untrack(|| below()));
        if v.is_finite() { v.max(0.0) } else { 0.0 }
    }

    /// Notes a retry of the reveal just asked of `target`, with `target`'s transform now that
    /// its handler and the effects it woke have run.
    fn note_retry(&self, target: ElementId) {
        let transform = self.tree.borrow().elements.get(target).map(|e| e.transform);
        let mut state = self.reveal.borrow_mut();
        if state.target == Some(target) {
            state.retry = transform;
        }
    }

    /// [`App::reveal_focus`] for a focused element `e` without a text input: its whole box,
    /// once per move of the focus to it (so a page that scrolled it away is not undone), and
    /// again when its `on_reveal` ancestor changed or got shorter, or `again` was asked for.
    fn reveal_box(&self, e: ElementId, ask: bool, again: bool) {
        // A pinned element shows as it is.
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

    /// Repaints everything at the next frame, for a new surface that starts blank. Layout is
    /// kept: nothing is laid out again unless something else changed. (The host still has the
    /// glyph atlas uploaded again for a new GPU texture.)
    pub fn repaint_all(&mut self) {
        self.tree.borrow_mut().paint_dirty = true;
    }

    /// How many times a text was measured since the app was made. Read by
    /// [`AppCounts`](crate::testing::AppCounts).
    pub(crate) fn measure_calls(&self) -> u64 {
        self.tree.borrow().measure_calls
    }

    /// How many layout passes ran since the app was made (a frame lays out only when something
    /// changed its layout). Read by [`AppCounts`](crate::testing::AppCounts).
    pub(crate) fn layout_passes(&self) -> u64 {
        self.tree.borrow().layout_passes
    }

    /// How many elements are alive now. Read by [`AppCounts`](crate::testing::AppCounts).
    pub(crate) fn live_elements(&self) -> usize {
        self.tree.borrow().elements.live()
    }

    /// How many ids the back-handler list holds (see [`Tree::register_back_target`]).
    #[cfg(test)]
    pub(crate) fn back_target_count(&self) -> usize {
        self.tree.borrow().back_targets.len()
    }

    /// How many elements have a content inset (see [`Tree::set_content_inset`]).
    #[cfg(test)]
    pub(crate) fn content_inset_count(&self) -> usize {
        self.tree.borrow().content_inset_count()
    }

    /// How many layout nodes are alive now (one per element). Read by
    /// [`AppCounts`](crate::testing::AppCounts).
    pub(crate) fn layout_nodes(&self) -> usize {
        self.tree.borrow().layout.node_count()
    }

    /// The room, in entries, the frame's working lists keep beyond what they hold: the paint
    /// walk's, the spare hit list, the slack of the last hit list, the tickers' calls and the
    /// editors' geometry.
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

    /// How many reactive nodes (signals, memos, effects, scopes) are alive now. Read by
    /// [`AppCounts`](crate::testing::AppCounts).
    pub(crate) fn live_reactive_nodes(&self) -> usize {
        self.rt.live_count()
    }

    /// Applies one keyboard call to the focused field, as Android's `BaseInputConnection`
    /// does (see `EditBuffer`'s keyboard methods), and returns true. Without a focused field it
    /// changes nothing and returns false, as it does before the flush has started input for a
    /// newly focused field (the text of a commit or composition it drops is wiped); the other
    /// keyboard and key calls are gated the same way.
    ///
    /// After an edit the keyboard gets a [`PlatformRequest::SelectionChanged`] with where the
    /// selection ended up, even when it did not move (a caret placed inside a grapheme is
    /// rounded), not a restart (unless the edit filter changed the edit, below). Inside
    /// `BeginBatch`/`EndBatch` (they nest) the report, or the filter's restart, waits for the
    /// outermost end; an unbalanced `EndBatch` is ignored. `Action` and `Menu` go to the
    /// field's `on_action` and `on_menu`. `Reset` (a new connection, which reads the
    /// field's state itself) finishes the composition and closes any batch the old connection
    /// left open, and reports nothing. Like [`App::back`], the effects it wakes run before this
    /// returns.
    ///
    /// On a [read-only](InputConfig::read_only) field `Commit`, `Compose`, `ComposeRegion` and
    /// the two deletes change nothing and return false (the text of a commit or composition is
    /// wiped); the other calls work. On a field that [allows no copy](InputConfig::copy_allowed)
    /// a `Menu` of Copy or Cut does nothing and returns false.
    ///
    /// The field's [edit filter](crate::EditFilter) runs on the text of a `Commit` and a
    /// `Compose`. When it changes that text, the keyboard gets a
    /// [`PlatformRequest::StartInput`] with `focus_moved` false in place of the selection
    /// report (at the outermost `EndBatch` inside a batch; none after a `Reset`): its idea of
    /// the text is wrong, so it starts again from the field's own. A filter that disposes the
    /// field's buffer drops the edit.
    ///
    /// # Panics
    ///
    /// When a handler or the field's edit filter panics (after the flush; it is kept, and a
    /// filter's panic leaves the buffer as it was), or re-raises the first panic of an effect
    /// the flush ran.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_edit(&mut self, edit: ImeEdit) -> bool {
        self.pending_step.set(None);
        let Some((id, input)) = self.keyboard_input() else {
            wipe::wipe_dropped_edit(edit);
            return false;
        };
        // A read-only field's edits are refused as those of a field nobody typed into.
        if edit.changes_text() && self.is_read_only_input(&input) {
            wipe::wipe_dropped_edit(edit);
            return false;
        }
        if let ImeEdit::Menu(action) = edit
            && self
                .rt
                .enter(|| untrack(|| (input.config)()))
                .refuses_menu(action)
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
                let config = self.rt.enter(|| untrack(|| (input.config)()));
                let seen = self
                    .rt
                    .enter(|| untrack(|| buffer.with(|b| Reported::of(config, b))));
                let mut ime = self.ime.borrow_mut();
                ime.batch = 0;
                ime.pending = false;
                // The new connection reads the field's own state: a restart a batch held is
                // not needed.
                ime.restart = false;
                // A read-only field has no keyboard to reset.
                ime.reported = (!config.read_only).then_some(seen);
            }
        }
    }

    /// Whether `input`'s config is [read-only](InputConfig::read_only) now.
    fn is_read_only_input(&self, input: &TextInputSlot) -> bool {
        self.rt.enter(|| untrack(|| (input.config)())).read_only
    }

    /// Whether `input` is a secret to the keyboard: its config says so or its buffer is a
    /// secret one ([`InputConfig::for_keyboard`]). What a secret field hands the keyboard is
    /// keyed on this, so a secret field over a plain buffer, and a plain field over a secret
    /// buffer, both answer bullets. A secret is one line to the keyboard, whatever its config
    /// says (see [`App::input_config`]).
    fn is_secret_input(&self, input: &TextInputSlot) -> bool {
        matches!(self.keyboard_config(input).kind, InputKind::Secret { .. })
    }

    /// `input`'s config as the keyboard is told it ([`InputConfig::for_keyboard`]).
    fn keyboard_config(&self, input: &TextInputSlot) -> InputConfig {
        let buffer = input.buffer;
        self.rt.enter(|| {
            let config = untrack(|| (input.config)());
            let secret = untrack(|| buffer.try_with(EditBuffer::is_secret)) == Some(true);
            config.for_keyboard(secret)
        })
    }

    /// Ends `buffer`'s composition, keeping its text. True when there was one (the buffer was
    /// written, so its effects need a flush).
    fn finish_composing(&self, buffer: Signal<EditBuffer>) -> bool {
        self.rt.enter(|| {
            let composing = untrack(|| buffer.try_with(|b| b.composing().is_some())) == Some(true);
            if composing {
                buffer.update(EditBuffer::finish_composing);
            }
            composing
        })
    }

    /// A keyboard query on the focused field: up to `n` UTF-16 units before or after the
    /// selection (`Some("")` at the text's edge), the selected text (`None` when nothing is
    /// selected, as Android's `getSelectedText` gives null), or the text of a UTF-16 range
    /// ([`ImeText::Range`], held to the text). A secret answers `•` per UTF-16 unit, so
    /// offsets still line up. `None` without a focused field.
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
        // A secret field over a plain buffer gave its text: it never leaves. (A secret buffer
        // already gave bullets; they become the same bullets, whatever the config says.)
        if secret {
            let units = text.encode_utf16().count();
            wipe(&mut text);
            text = std::iter::repeat_n(BULLET, units).collect();
        }
        Some(text)
    }

    /// The focused field's selection and composing range, and its length, in UTF-16 units.
    /// `None` without a focused field.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_selection(&self) -> Option<(ImeSelection, usize)> {
        let (_, input) = self.keyboard_input()?;
        let buffer = input.buffer;
        Some(self.rt.enter(|| untrack(|| buffer.with(ime_selection))))
    }

    /// The focused field's config, for the platform to set up the keyboard. `None` without a
    /// focused field. A field over a secret buffer ([`EditBuffer::new_secret`]) is a masked
    /// [`InputKind::Secret`] whatever kind its config names, and a secret asks for no
    /// suggestions; the [`PlatformRequest::StartInput`] config is the same. A secret is always
    /// one line to the keyboard: a `Multiline` config over a secret buffer is told as a
    /// one-line password, so the keyboard's Enter is the editor action (Android has no multi-line
    /// password input type).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn input_config(&self) -> Option<InputConfig> {
        let (_, input) = self.keyboard_input()?;
        Some(self.keyboard_config(&input))
    }

    /// The element that has the keyboard focus ([`Env::focus`]), or `None`. A host that repeats
    /// a held key compares it with the one at the press, so a held key does not go on typing
    /// into an element the focus moved to. No heap operation.
    pub fn focused_element(&self) -> Option<ElementId> {
        let focus = self.env.focus;
        self.rt.enter(|| focus.get_untracked())
    }

    /// Handles one key press (a hardware keyboard's, a D-pad's, or one a soft keyboard sent);
    /// true when handled. False for keys that are neither the focused field's nor moves of the
    /// focus (Escape, control characters, Meta and unknown Ctrl shortcuts, any key when
    /// nothing is focusable), so the platform can act on them (Back among them).
    ///
    /// Keyboard focus ([`Env::focus`]) goes through the focus order: what the accessibility
    /// tree offers `Focus` on (enabled, painted, shown elements with a click or a live text
    /// input, and scrollers with room to page and no such element painted inside), depth
    /// first, with an element's on-top children after its others, which is the tree's order.
    /// While a [modal](crate::Semantics::modal) element is shown, the order holds only what
    /// is inside it, so the focus cannot leave it.
    ///
    /// - **Tab** and **Shift+Tab** move the focus to the next and the previous element,
    ///   wrapping at the ends (from nothing focused: the first and the last, passing over those
    ///   under a bar over their scroller, [`BuildCx::bind_content_inset`], so nothing scrolls
    ///   back).
    /// - **A [focus group](BuildCx::set_focus_group)** is one Tab stop: Tab leaves it in one
    ///   step and enters it at its selected member (else the first, or the last going
    ///   backwards). Arrows inside it stay in it and stop at its ends, with no paging.
    /// - **In a scroller** ([`BuildCx::on_scroll_page`]), a move that would leave it from the
    ///   focused element, or wrap, while it can still page that way pages it instead. After
    ///   the next paint the focus goes on to the first element the page brought into view in
    ///   that direction; when none came, to the scroller if it is a focus stop itself, else
    ///   it stays where it was (still in view, in the page's overlap). Any input before then
    ///   cancels that. Tab pages any scroller; an arrow only one along its axis (Up and Down
    ///   a vertical one, Left and Right a horizontal one), the nearest such one up from the
    ///   focus. The focused element's box is revealed in its scroller after a paint
    ///   ([`BuildCx::on_reveal`]).
    /// - **Off a field**, the arrows move the focus (Up and Left back, Down and Right on), and
    ///   **Enter** or **Space** clicks the focused element as an accessibility service does
    ///   (its `on_activate`, else its tap handlers at the middle of its painted box), writing
    ///   [`Env::press`] first, as a touch does. A repeat of a held Enter or Space is taken but
    ///   clicks nothing: one press, one click. A container whose children lie in rows and columns
    ///   says itself where an arrow goes ([`BuildCx::on_arrow_key`]).
    /// - **The context-menu key** calls the nearest [`on_context_key`](BuildCx::on_context_key)
    ///   handler from the focused element up (not on a disabled element). Its repeats are taken
    ///   and call nothing. Without such a handler it goes on to the claims below.
    /// - **A claimed key** ([`BuildCx::on_key`]): off a field, any key but Tab goes to the key
    ///   handlers from the focused element up, the nearest first, until one takes it; one on an
    ///   element that is not shown, is behind a shown modal element, is disabled or has an
    ///   [enabled value](BuildCx::bind_enabled) that reads false is passed over. A repeat
    ///   reaches them too. A claimed arrow moves no focus, in a focus group too.
    /// - **An adjustable element** ([`BuildCx::on_adjust`]) that has the focus and a usable
    ///   [range](crate::Semantics::range) takes the unmodified keys no claim took: Right and Up
    ///   step it up, Left and Down down, Home and End set its ends, Page Up and Page Down move
    ///   it a tenth of the range. Its arrows move no focus, in a focus group too. Repeats
    ///   adjust it again.
    /// - **A [shortcut](BuildCx::on_shortcut)** runs for a key with exactly its modifiers that
    ///   nothing above took, and the focused field did not take.
    /// - **In the focused field:**
    ///   - **Arrows** move the caret (Shift extends; Ctrl moves by word). Up and Down go a
    ///     line through the field's layout, aiming for the same x until another move or an
    ///     edit, and collapse a selection to its start (Up) or end (Down) without Shift.
    ///     Without modifiers, a hardware Up or Down moves the focus instead in a one-line
    ///     field, and in a multiline one from its first (Up) or last (Down) line when nothing
    ///     is selected; with nowhere to go, it moves the caret. A soft keyboard's Up and Down
    ///     always stay with the caret.
    ///   - **Home and End** go to the line's edges, with Ctrl to the text's.
    ///   - **Backspace, Delete and characters** edit at the selection. A character goes
    ///     through the field's [edit filter](crate::EditFilter): one it refuses, or one that
    ///     does not fit, is still the field's key and inserts nothing in place of the selection;
    ///     over an empty selection with nothing composing it changes nothing and the keyboard
    ///     hears nothing.
    ///   - **Enter** calls `on_action` with the config's action in a one-line field (false
    ///     when it has none), once for a held Enter: its repeats are taken and call nothing, since
    ///     each could submit again. It types a newline in a multiline one, repeats included.
    ///   - **Ctrl+A, Ctrl+C, Ctrl+X and Ctrl+V** go to `on_menu` (false when it has none). On a
    ///     field that [allows no copy](InputConfig::copy_allowed) Ctrl+C and Ctrl+X are taken and
    ///     do nothing.
    ///   - **Shift+Insert, Ctrl+Insert and Shift+Delete** are Ctrl+V, Ctrl+C and Ctrl+X, and a
    ///     **character with Alt** is left to a shortcut, each where the host set that rule
    ///     ([`App::set_field_key_rules`]).
    ///   - **A soft keyboard's Tab** moves only between text inputs.
    ///
    ///   The keyboard hears of the result as a selection change, as after [`App::ime_edit`].
    ///   A field the keyboard was not started for yet (see [`App::ime_edit`]) takes no keys
    ///   but Tab.
    ///   A [read-only](InputConfig::read_only) field starts no keyboard but takes keys as soon
    ///   as it has the focus; it does not handle Backspace, Delete, characters or a multiline
    ///   Enter, and its moves, Ctrl shortcuts and Enter action work.
    ///
    /// The steps, in the order a key is tried, each taking the key from the ones after it: the
    /// focused field's menu while it shows ([`BuildCx::on_menu_key`]); Tab;
    /// the context-menu key; the focused field's own keys; claimed keys; the adjustable keys;
    /// the arrows' focus moves (a focus group's among them); Enter and Space on the focused
    /// element; shortcuts.
    ///
    /// A key that moved the focus, paged, clicked, adjusted or was claimed switches to key mode:
    /// the focused element shows its [focus ring](crate::Semantics::focus_ring) until the next
    /// touch or accessibility action. A key a field took as an edit leaves the mode as it was.
    /// Like [`App::back`], the effects a key wakes run before this returns.
    ///
    /// # Panics
    ///
    /// When a handler panics (after the flush; it is kept), or re-raises the first panic of
    /// an effect the flush ran.
    pub fn key_event(&mut self, e: KeyEvent) -> bool {
        self.pending_step.set(None);
        if !e.soft {
            // No flush here: one before the key would start a field's input early. A key that
            // is taken flushes.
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

    /// A key for the focused field `id` (see [`App::key_event`]).
    fn field_key(&self, id: ElementId, input: &TextInputSlot, e: KeyEvent) -> Routed {
        let config = self.rt.enter(|| untrack(|| (input.config)()));
        let multiline = config.kind == InputKind::Multiline;
        let Some(command) = key_command(e.key, e.modifiers, multiline, self.field_key_rules) else {
            return Routed::Unhandled;
        };
        // Typing and deleting are what a read-only field refuses; its moves, Copy, Select all
        // and Enter action go on.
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
            // Taken, with nothing done: a shortcut of the app's on the key is not the field's
            // Copy, and would run in its place.
            return Routed::Edited;
        }
        // A held Enter runs the action once: each repeat could be one more sign-in. A field with
        // no action leaves the repeat to the platform, as it does the press.
        if command == KeyCommand::Action && e.repeat {
            let has_action = self
                .tree
                .borrow_mut()
                .elements
                .get_mut(id)
                .is_some_and(|el| ime_action_slot(el).is_some());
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

    /// Whether Down (Up when `!down`) leaves the field rather than moving its caret: always
    /// in one line; in several, from the last (first) line of its last paint, with nothing
    /// selected (a selection collapses first).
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

    /// Moves the focus one step through the focus order (see [`App::key_event`]), then
    /// flushes. True when it moved, or when a scroller paged instead. False when nothing else
    /// takes the focus.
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
        // An arrow inside a focus group stays in it: it stops at the ends and pages nothing. From
        // behind a shown modal element it goes into the modal, as every move does.
        let in_group = m.axis.is_some() && order.starts_in_group() && !behind_modal;
        let next = if in_group {
            self.group_neighbour(&order, from, m.forward)
                .map(|e| (e, false))
        } else {
            self.step_into_view(&order, from, m.forward)
        };
        // Rows below a scroller's edge are not painted, so not in the order yet: a move that
        // would leave the scroller, or wrap, pages it while it has more that way. Not from
        // behind a shown modal element.
        // A Tab leaves a group in one step, so it pages no scroller that is part of the group.
        let around = match order.own_group() {
            Some(group) => self
                .tree
                .borrow()
                .elements
                .get(group)
                .and_then(|g| g.parent),
            None => from,
        };
        // Going back, a pinned element lies above what shows, past what the scroller has there.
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
                // The user paged away from the focus: a reveal still due for it (no frame
                // came between) would undo the page.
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

    /// The next stop of `order` from `from` (see [`FocusOrder::step`]). From nothing focused it
    /// is the first stop clear of the start bars over the scrollers around it (the last one
    /// clear of the end bars, going back; [`BuildCx::bind_content_inset`]), so the focus starts
    /// on a row in view and nothing scrolls; the first (last) stop when none is.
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

    /// Where a move to `next` lands: the chosen member of the focus group it enters, also when
    /// that one is scrolled out of view. The focus brings it in: the reveal check after the next
    /// paint asks its scroller to show it.
    fn group_entry(&self, order: &FocusOrder, next: ElementId) -> ElementId {
        let Some(group) = order.enters_unchosen(next) else {
            return next;
        };
        let alive = |e| self.input_of(e).is_some();
        let chosen = accessibility::Member::Chosen;
        accessibility::out_of_view(&self.tree.borrow(), &alive, group, chosen, &|_| false)
            .unwrap_or(next)
    }

    /// Where an arrow key goes inside the focus group `from` is in: to the neighbour that shows,
    /// else to one that a scroller has out of view.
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

    /// Pages `scroller` on (back when `!forward`); true when it moved, which is a press on
    /// the scroller ([`Env::press`]). A panicking handler is kept and its panic re-raised
    /// after the flush.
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

    /// After a paint, before the reveal check: the step a page put off (see
    /// [`App::key_event`]). It goes on only when the focus is still where the page left it
    /// (or was dropped with its removed element, a row a virtual list let go): to the next
    /// element of the order inside the scroller, else the first (last, going back) one inside
    /// it, else the scroller itself when it is a [stop](accessibility::scroll_stops); else it stays.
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
            // The scroller only when it is a stop itself (the keyboard and a service agree):
            // otherwise the focus stays where it was, still in view in the page's overlap.
            next.or_else(|| order.ids().any(|e| e == p.scroller).then_some(p.scroller))
        };
        if target.is_some() && target != now {
            self.rt.enter(|| focus.set(target));
            self.flush();
        }
    }

    /// Enter or Space off a field: the focused element's click, as a service's (see
    /// [`App::accessibility_action`]), with [`Env::press`] written first; a `repeat` is taken
    /// with no click. An element made since the last paint under what shows (a sheet the
    /// context-menu key just opened) takes it too, through [`App::new_click`]. Unhandled when
    /// nothing is focused, or the focus is on what offers no click (not shown, disabled, with
    /// nothing a click runs, or its [enabled value](BuildCx::bind_enabled) false), a repeat too.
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
        // The enabled value is read in the guarded section: a memo that panics there is
        // flushed after, as a handler is. One read covers both clicks below.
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

    /// A click on `e`, made since the last paint, so it has no painted box to tap the middle
    /// of: its `on_activate`, else its `on_tap`. One with only a positioned tap handler takes
    /// no click until it is painted. Its one caller, [`App::key_click`], has read the enabled
    /// value already.
    fn new_click(&self, e: ElementId) -> bool {
        if self.call_at(e, &|el| Some(activate_slot(el)), |h| h()) {
            return true;
        }
        self.call_at(e, &|el| Some(tap_slot(el)), |h| h())
    }

    /// The context-menu key: the nearest [`on_context_key`](BuildCx::on_context_key) handler
    /// from the focus up, on an element that is not disabled. A `repeat` is taken with no call.
    fn context_key(&self, repeat: bool) -> Routed {
        let focus = self.env.focus;
        let Some(from) = self.rt.enter(|| focus.get_untracked()) else {
            return Routed::Unhandled;
        };
        let target = {
            let tree = self.tree.borrow();
            let mut cur = Some(from);
            let mut found = None;
            // `Tree::set_children` refuses cycles; the bound is a second guard.
            for _ in 0..=tree.elements.len() {
                let Some(el) = cur.and_then(|id| tree.elements.get(id)) else {
                    break;
                };
                if el.on_context_key.is_some() {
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
            self.call_at(target, &|el| Some(context_key_slot(el)), |h| h())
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
            // Any key but Up and Down ends the run of line moves that kept the goal x, even
            // one that moves nothing (End at the line's end).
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

    /// Up or Down: `lines` through the field's last painted layout, keeping the goal x while
    /// the caret is still where the previous Up or Down left it.
    fn line_key(&self, input: &TextInputSlot, lines: i32, extend: bool) {
        let buffer = input.buffer;
        let (anchor, focus, selection, revision) = self.rt.enter(|| {
            untrack(|| buffer.with(|b| (b.anchor(), b.focus(), b.selection(), b.revision())))
        });
        if !extend && !selection.is_empty() {
            // As Android's `Selection.moveUp`/`moveDown`: a selection collapses first.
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
            // Not painted yet: Up and Down at the first and last line go to the text's edges.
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

    /// Pastes `text` (the clipboard's, after a [`PlatformRequest::Paste`]) over the focused
    /// field's selection, as much of it as fits the buffer's limit, and returns true. Empty
    /// text changes nothing. False without a focused field, and on a
    /// [read-only](InputConfig::read_only) one, which the text is not pasted into. The field's
    /// [edit filter](crate::EditFilter) runs on it first. The keyboard hears of it as a
    /// selection change, unless the filter left nothing of it over an empty selection with
    /// nothing composing: that changes nothing, and the keyboard hears nothing.
    ///
    /// # Panics
    ///
    /// When the field's edit filter panics (after the flush; the buffer is as it was), or
    /// re-raises the first panic of an effect the flush ran.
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

    /// The platform put the [`PlatformRequest::Copy`] with `serial` on the clipboard. When
    /// that copy was a [`clipboard_cut`](crate::clipboard_cut)'s, the cut text goes now, if its
    /// buffer still has the same text and selection and the field it was cut in has kept the
    /// focus and stayed enabled since (see [`clipboard_cut`](crate::clipboard_cut)); a copy
    /// that failed is never confirmed, so its text stays. True when a buffer changed (a frame
    /// is wanted). Like [`App::paste`], the effects it wakes run before this returns.
    ///
    /// # Panics
    ///
    /// Re-raises the first panic of an effect the flush ran.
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
        // A field that turned secret since the cut was queued keeps its text: `cut` would hand
        // back a copy of it that nothing wipes.
        if let Some(input) = cut.element.and_then(|e| self.input_of(e)) {
            self.secure_buffer(&input);
            if self.is_secret_input(&input) {
                // `secure_buffer` may have written the buffer: its effects run before this returns.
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

    /// The platform requests queued since the last call, oldest first. The host takes them
    /// after every call into the app (a frame included: a clipboard clear comes from a timer).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_requests(&mut self) -> Vec<PlatformRequest> {
        self.outbox.take()
    }

    /// Edits the focused field's buffer on behalf of the keyboard or a key. The keyboard
    /// knows of the new text (it made it), so the next report is a selection change, not a
    /// restart; it is sent even if the selection did not move. An edit the filter changed asks
    /// for the restart itself (`ImeState::restart`).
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

    /// The keyboard's target ([`App::focused_input`]) alone, for tests.
    #[cfg(test)]
    pub(crate) fn input_target(&self) -> Option<ElementId> {
        self.focused_input().map(|(id, _)| id)
    }

    /// The keyboard's target and its text input: the focused element ([`Env::focus`]) when it
    /// has a live text input, otherwise `None` (nothing focused, or a focused button).
    ///
    /// The flush follows it to start and hide the keyboard. Keyboard and key calls also need
    /// the keyboard to have been started for it ([`App::keyboard_input`]): a flush that hit
    /// its round cap may have moved the focus after the last start.
    fn focused_input(&self) -> Option<(ElementId, TextInputSlot)> {
        let focus = self.env.focus;
        let id = self.rt.enter(|| focus.get_untracked())?;
        self.input_of(id).map(|input| (id, input))
    }

    /// What keyboard and key calls edit: the [keyboard's target](App::focused_input), once the
    /// keyboard was started for it. Until then they would edit a field the keyboard does not
    /// know about.
    fn keyboard_input(&self) -> Option<(ElementId, TextInputSlot)> {
        let started = self.ime.borrow().focused;
        self.focused_input().filter(|&(id, _)| started == Some(id))
    }

    /// Whether `e` is the field that key calls edit and that has a keyboard to show: not one
    /// whose config is [read-only](InputConfig::read_only).
    fn keyboard_wanted(&self, e: ElementId) -> bool {
        self.keyboard_input()
            .is_some_and(|(id, input)| id == e && !self.is_read_only_input(&input))
    }

    /// `id`'s text input, if `id` is alive, has one, and its buffer is alive.
    fn input_of(&self, id: ElementId) -> Option<TextInputSlot> {
        let input = {
            let tree = self.tree.borrow();
            tree.elements.get(id)?.text_input.clone()?
        };
        let buffer = input.buffer;
        self.rt.enter(|| buffer.is_alive()).then_some(input)
    }

    /// After a flush: compares the [keyboard's target](App::focused_input) with what the
    /// keyboard was last told, and queues what it needs. With no target (nothing focused, or
    /// an element without a text input) the keyboard hides, once, and the field it left stops
    /// composing. A focus on an element that is gone, or alive but no longer attached to the
    /// root, becomes `None` first, so a detached field takes that path too. Returns whether
    /// it wrote the focus signal or a buffer, or ran a request's fallback, so that a flush follows.
    ///
    /// Before all that, a waiting [focus request](crate::FocusHandle::focus) is applied: when
    /// it moved the focus, this returns at once, and the next round runs the write's effects,
    /// then tells the keyboard, as after a tap. When it named the text input the keyboard was
    /// already started for, the keyboard is asked to show again, as a second tap does.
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
        // Focus stays on an attached element of any kind; a removed or detached one loses it.
        // Checked after the flush, so an element detached and attached again within one
        // flush keeps it.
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
            // A read-only field started no keyboard, so leaving it has none to hide.
            if keyboard_up {
                self.outbox.push(PlatformRequest::HideKeyboard);
            }
            wrote |= self.leave(left);
        }
        Synced::of(wrote)
    }

    /// Focus left `left`: its composition ends, keeping the text, as Android's
    /// `closeConnection` does. The keyboard's own finish goes to a connection that is closed
    /// by then, so the app does it. True when that wrote the buffer.
    fn leave(&self, left: Option<ElementId>) -> bool {
        left.and_then(|id| self.input_of(id))
            .is_some_and(|input| self.finish_composing(input.buffer))
    }

    /// The keyboard's side of a focused read-only input `id`: no keyboard is started for it, and
    /// one that was up (for another field, or for this one before it turned read-only) is
    /// hidden. A composition it had ends, keeping its text. The input stays the target of
    /// key calls, so its selection and copy keys work. True when that wrote the buffer.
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

    /// Queues `StartInput` when `id` is newly focused, its config changed, its text changed
    /// behind the keyboard's back, or the edit filter changed a keyboard edit and no batch is
    /// open; otherwise `SelectionChanged` when its selection or composition changed or a
    /// keyboard edit is waiting for its report, unless a batch is open. When the focus moved, the field it left stops composing first. True when that
    /// wrote a buffer, so its effects need a flush.
    fn report(&self, id: ElementId, input: &TextInputSlot) -> bool {
        let left = self.ime.borrow().focused.filter(|&f| f != id);
        let wrote = self.leave(left) | self.secure_buffer(input);
        let buffer = input.buffer;
        let config = self.rt.enter(|| untrack(|| (input.config)()));
        let (seen, focus) = self
            .rt
            .enter(|| untrack(|| buffer.with(|b| (Reported::of(config, b), b.focus()))));
        let mut ime = self.ime.borrow_mut();
        // The goal x lasts only while the caret is where the last Up or Down put it: a
        // selection change from anywhere else (a tap, the keyboard, app code) ends it, even
        // one that comes back.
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
        // The filter's restart waits for the keyboard's outermost batch end, as a selection
        // report does: a batch is one edit to the keyboard.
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
            // A restarted keyboard starts with no batch open.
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

    /// Whether a frame draws new glyphs only up to a budget of counted work, so that a page full
    /// of letters never shown before does not hold the frame up: about 1.5 ms of a release build on
    /// an Apple M4, and about 8 ms in a frame in which all of the window's text is new (the first
    /// one, and those after a new scale, font scale, weight or font and after a wipe). The lines
    /// that need more are left out of the scene, whole (a [text input](crate::Editable) shows the
    /// letters it has), and come in the next frames, which are wanted until the last one is there
    /// ([`FrameOutput::wants_next`]). The layout and the accessibility tree have the whole text
    /// from the first frame. See [`TextPainter::begin_frame`].
    ///
    /// Off by default, so a test draws every line in one frame; the hosts of the framework turn
    /// it on.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_first_draws_bounded(&mut self, on: bool) {
        self.first_draws_bounded = on;
    }

    /// The text painter, for the host to take atlas uploads.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn text_painter_mut(&mut self) -> &mut TextPainter {
        &mut self.text
    }

    /// Gives back a scene a renderer is done with, for the next frame to be built in: it is
    /// emptied here and keeps its memory, so a steady frame allocates no scene. One is kept;
    /// a second replaces the first. A scene with room for far more than the last frame drew
    /// (more than 4 times as many instances of a kind, and more than 1,024) is dropped
    /// instead, so the memory of one long screen is not kept for good. After a wipe
    /// ([`App::wipe_sensitive`]) and until the next frame paints, a scene given back is
    /// overwritten ([`Scene::wipe`]) before it is kept or dropped: it was drawn before the wipe.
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

    /// The warnings queued since the last call ([`warn`](crate::warn)), one per kind with the
    /// count of each, in the order each kind was first queued. The host takes them after every
    /// frame and logs them: they hold kind names and counts only, never text the app shows.
    ///
    /// The framework's own kinds: `LayoutTooDeep` (a layout left out elements nested more than
    /// 256 levels deep; counted once per spell of being too deep), `PluginEventsDropped`
    /// (plugin events dropped because the UI thread's inbox was full), `IconTooBig` and
    /// `IconMalformed` (an icon that cannot be drawn; the names of
    /// [`IconProblem::kind`](crate::IconProblem::kind)), and `WarningsDropped` (see
    /// [`warn`](crate::warn)). `framebind-widgets` adds `ListRowsCut`, `DialogButtonsCut` and
    /// `SnackbarWithoutHost`.
    pub fn take_warnings(&mut self) -> Vec<Warning> {
        self.warnings.take()
    }

    /// The fonts changed under the text (the painter's font reading thread answered: see
    /// `TextPainter::poll_fonts`): every text element drops its cached layouts and is laid out
    /// again at the next frame, which is wanted. Text that waited on a font, drawn with the
    /// primary font's `.notdef` so far, then shows in the font that has it.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn fonts_changed(&mut self) {
        self.tree.borrow_mut().relayout_text();
    }

    /// The focused field's buffer revision (see `EditBuffer::revision`): it changes with every
    /// change of the text, and only then. `None` without a focused field. A host that put
    /// text in the field compares it later to tell whether anything rewrote the field since,
    /// even to the same length with the caret in the same place.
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
    /// Wipes the text of each copy request the host never took ([`PlatformRequest::Copy`]), then
    /// closes the plugin bridge (pending calls end with `HostGone`, blocked callers wake, the
    /// native side is let go) and the [`ui_channel`](crate::ui_channel) inbox (sends return
    /// `Closed`), then drops what waits for the UI thread, which no delivery takes now: here a
    /// sensitive reply or event, or a queued value that wipes itself, is wiped, even when a
    /// bridge clone or a sender (another thread's handle, a JNI handle) outlives the app.
    ///
    /// # Panics
    ///
    /// Re-raises the first panic of a queued value's `Drop` (a `spawn` result's panic payload
    /// included), the wake hook's or a waiting `spawn` job's, after all of them dropped and
    /// the pool closed. While the thread already unwinds, none is re-raised: the panic in
    /// flight goes on. A panic in the native side's `Drop` during the bridge's close skips
    /// the inbox's close here: the inbox closes when it drops, as the app's fields drop during
    /// that unwind.
    ///
    /// A link's or a shared text's request the host never took is wiped with the copies.
    fn drop(&mut self) {
        self.wipe_queued_copies();
        self.plugins.bridge.close();
        drop(self.plugins.bridge.take_inbox());
        self.ui_inbox.close();
    }
}

/// The caret of `editable` (`at_caret`), or else its whole box, plus [`REVEAL_MARGIN_DP`] each
/// way, in the local dp of its nearest `on_reveal` ancestor, along that ancestor's axis, where
/// the next paint puts it: the layout frames up the chain mapped by the transforms of every
/// ancestor up to the target, its own included (a scale on the way makes the caret's box
/// smaller or larger by it, as it is drawn). An editable missing from `hits` (culled)
/// gives its whole box, since its caret is from an older paint. `below` dp more are added
/// past the bottom along a vertical axis ([`BuildCx::bind_reveal_below`]). `None` without such an
/// ancestor.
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
            return None; // drawn at the window's corner: no scroller around it moves it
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
        if parent.on_reveal.is_some() {
            break (parent_id, parent);
        }
        cur = parent_id;
        steps += 1;
        if steps > tree.elements.len() {
            return None; // cannot happen (cycles are refused); belt and braces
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
    // A whole box asked for is as good as painted: it comes from the layout.
    let painted = caret.is_some() || !at_caret;
    let rect = caret.unwrap_or_else(|| {
        let f = tree.layout.frame(el.node);
        [0.0, 0.0, f.w, f.h]
    });
    let horizontal = target.on_pan.is_some() && target.pan_axis == Axis::Horizontal;
    let tf = tree.layout.frame(target.node);
    // The box's extent along the axis as drawn: a scale on the way multiplies it.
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

/// Selects from `anchor` to `to` when extending, else puts the caret at `to`.
fn select_to(b: &mut EditBuffer, anchor: usize, to: usize, extend: bool) {
    if extend {
        b.select(anchor, to);
    } else {
        b.set_caret(to);
    }
}

/// A handler taken out of its element while it runs, so it can run with no tree borrow held.
/// Put back on drop (on unwind too) unless the element is gone or got a new handler meanwhile.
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
        // Dropped after the borrow ends.
        drop(leftover);
    }
}

/// Measures text leaves in dp: the max width goes to physical px for `TextPainter::layout`, and
/// the size comes back divided by the scale. Text styles are adjusted by `text_adjust`.
struct Measurer<'a> {
    elements: &'a mut Elements,
    text: &'a mut TextPainter,
    scale: f32,
    /// Physical px per text dp (the scale × the font scale) and the font weight adjustment.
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
