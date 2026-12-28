//! Android's UI-thread host: [`HostCore`] with TalkBack's adapter, a hardware keyboard's dead keys
//! and the platform's flings.
//!
//! Everything from Kotlin is untrusted and is checked before it reaches the app.

use accesskit_android::PlatformAction;
use accesskit_android::jni::Env;
use accesskit_android::jni::errors::Result as JniResult;
use accesskit_android::jni::objects::JObject;
use framebind_core::{App, FlingCurve, ImeEdit, ImeText, InputKind, KeyEvent, PlatformRequest};
#[cfg(test)]
use framebind_render::geometry::Size;
use framebind_text::FontCollection;
use std::sync::Arc;

use zeroize::Zeroizing;

use crate::accessibility::A11y;
use crate::ime::{self, DeadKeys, DeadStep, Request};
use crate::vsync::VsyncSlot;
use fling::FlingLimitsPx;
use framebind_host::app_config::AppConfig;
#[cfg(target_os = "android")]
pub use framebind_host::host::init::init_guarded;
use framebind_host::host::{AccentHold, HostCore};
pub use framebind_host::host::{Log, PointerSample};
use framebind_host::plugin_native::QueueNative;
#[cfg(test)]
use framebind_render::backend::RenderBackend;

pub(crate) mod autofill;
#[cfg(feature = "lab")]
mod back_log;
pub(crate) mod fling;
pub(crate) mod values;

pub struct Host {
    core: HostCore,
    /// As Kotlin last sent them. `None` until then, and flings follow the spline.
    fling_px: Option<FlingLimitsPx>,
    /// The app's choice, from [`AppConfig::with_fling_curve`].
    fling_choice: FlingCurve,
    a11y: A11y,
    accents: Accents,
    /// The wanted present time of the next frame, shared with the vsync callback.
    vsync: Arc<VsyncSlot>,
    autofill: autofill::Autofill,
    /// Whether the activity is started (true until told otherwise) and resumed (false until told).
    shown: autofill::Shown,
    #[cfg(feature = "lab")]
    back_log: back_log::BackLog,
}

/// A hardware keyboard's held dead key, and where its accent shows.
#[derive(Default)]
struct Accents {
    dead: DeadKeys,
    dead_at: Option<AccentAt>,
}

/// Android 13, the first with `ClipDescription.EXTRA_IS_SENSITIVE`. `ClipClearPolicy.copyAllowed` in
/// Kotlin has the same limit.
const SENSITIVE_COPY_LEVEL: i32 = 33;

/// Where a held accent was put in the focused field, to tell whether it is still there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AccentAt {
    /// The composing range it was shown as, in UTF-16 units.
    range: (usize, usize),
    /// The field's length just after, in UTF-16 units.
    len_utf16: usize,
    /// The field's [`App::ime_revision`] just after. Any change of the text moves it on.
    revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyOutcome {
    /// The app took the key. Otherwise it goes on to the platform.
    pub handled: bool,
    /// A frame is wanted, for the key or for a held accent that went into the text first.
    pub wanted: bool,
}

impl KeyOutcome {
    /// The [`ime::KEY_HANDLED`] and [`ime::KEY_FRAME`] bits.
    pub fn bits(self) -> i32 {
        let handled = if self.handled { ime::KEY_HANDLED } else { 0 };
        let frame = if self.wanted { ime::KEY_FRAME } else { 0 };
        handled | frame
    }
}

impl Host {
    /// Builds the app of `config` and its host.
    pub fn new(fonts: FontCollection, log: Log, config: AppConfig) -> Host {
        let fling_choice = config.fling_curve();
        Host {
            #[cfg(feature = "lab")]
            back_log: back_log::BackLog::new(Arc::clone(&log)),
            core: HostCore::new(fonts, log, config),
            fling_px: None,
            fling_choice,
            a11y: A11y::default(),
            accents: Accents::default(),
            vsync: Arc::default(),
            autofill: autofill::Autofill::default(),
            shown: autofill::Shown {
                started: true,
                resumed: false,
            },
        }
    }

    /// The slot in which the vsync callback keeps the next frame's present time.
    pub(crate) fn vsync_slot(&self) -> Arc<VsyncSlot> {
        Arc::clone(&self.vsync)
    }

    pub(crate) fn core_mut(&mut self) -> &mut HostCore {
        &mut self.core
    }

    /// What depends on `Build.VERSION.SDK_INT`. Called once, before the first frame.
    ///
    /// Below API 33 the system has no mark for a sensitive copy, so Kotlin refuses to copy a shown
    /// secret and the app offers no Copy for one.
    pub fn set_os_level(&mut self, os_level: i32) {
        self.core
            .app_mut()
            .set_secret_copies(os_level >= SENSITIVE_COPY_LEVEL);
    }

    /// See [`HostCore::set_frame_stats_logged`].
    pub fn set_frame_stats_logged(&mut self, on: bool) {
        self.core.set_frame_stats_logged(on);
    }

    /// See [`HostCore::plugin_native`].
    pub fn plugin_native(&self) -> Arc<QueueNative> {
        self.core.plugin_native()
    }

    /// See [`HostCore::deliver_plugin`].
    pub fn deliver_plugin(&mut self) -> bool {
        self.core.deliver_plugin()
    }

    /// See [`HostCore::attach`].
    #[cfg(test)]
    pub fn attach(&mut self, backend: Box<dyn RenderBackend>, size: Size) {
        self.core.attach(backend, size);
    }

    /// See [`HostCore::resize`].
    #[cfg(test)]
    pub fn resize(&mut self, size: Size) {
        self.core.resize(size);
    }

    /// See [`HostCore::submitted_frames`].
    pub fn submitted_frames(&self) -> u64 {
        self.core.submitted_frames()
    }

    /// See [`HostCore::presented_frames`].
    pub fn presented_frames(&self) -> u64 {
        self.core.presented_frames()
    }

    /// See [`HostCore::page_dark`].
    pub fn page_dark(&self) -> bool {
        self.core.page_dark()
    }

    /// See [`HostCore::detach`].
    #[cfg(test)]
    pub fn detach(&mut self) {
        self.core.detach();
    }

    /// [`HostCore::config`]. A density change also rescales the platform's flings.
    pub fn config(
        &mut self,
        density: f32,
        font_scale: f32,
        font_weight_adjustment: i32,
        dark: bool,
    ) -> bool {
        let (limits, chose) = (self.fling_px, self.fling_choice);
        self.core.config(
            density,
            font_scale,
            font_weight_adjustment,
            dark,
            |app, density| fling::rescale_host_flings(app, density, limits, chose),
        )
    }

    /// See [`HostCore::insets`].
    pub fn insets(&mut self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        self.core.insets(left, top, right, bottom)
    }

    /// See [`HostCore::keyboard_inset`].
    pub fn keyboard_inset(&mut self, px: i32) -> bool {
        self.core.keyboard_inset(px)
    }

    pub fn touch(&mut self, sample: PointerSample) -> bool {
        self.core.touch(sample, &mut self.accents)
    }

    pub fn back(&mut self, kind: i32, fraction: f32, edge: i32) -> bool {
        let handled = self.core.back(kind, fraction, edge, &mut self.accents);
        #[cfg(feature = "lab")]
        self.back_log.event(kind, handled);
        handled
    }

    /// See [`HostCore::can_go_back`].
    pub fn can_go_back(&self) -> bool {
        let wanted = self.core.can_go_back();
        #[cfg(feature = "lab")]
        self.back_log.wanted(wanted);
        wanted
    }

    /// One keyboard call (`nativeImeEdit`). `op` is an `ime::OP_*` code, `text` UTF-16. A bad value
    /// rejects the whole call. True when a frame is wanted.
    pub fn ime_edit(&mut self, op: i32, text: Option<&[u16]>, a: i32, b: i32) -> bool {
        let Some(edit) = ime::ime_edit(op, text, a, b) else {
            return false;
        };
        // The keyboard computed the edit against a text that includes the shown accent. A commit or
        // compose replaces the accent, which is the composition. Any other edit gets it as plain
        // text first, so a Backspace takes the accent and not the character before it. Finishing
        // the composition, or marking a region as Gboard does after a selection change, moves
        // neither text nor caret, so the accent stays held.
        let mut wanted = false;
        match edit {
            ImeEdit::BeginBatch
            | ImeEdit::EndBatch
            | ImeEdit::FinishComposing
            | ImeEdit::ComposeRegion { .. } => {}
            ImeEdit::Commit { .. } | ImeEdit::Compose { .. } => self.accents.forget_accent(),
            _ => wanted |= self.accents.settle_accent(self.core.app_mut()),
        }
        wanted |= self.core.ime_edit(edit);
        self.want_frame_if(wanted);
        wanted
    }

    /// A keyboard text query (`nativeImeText`). `None` without a focused field, for a bad value,
    /// and for a selection query with nothing selected. A secret answers one `•` per UTF-16 unit.
    pub fn ime_text(&self, which: i32, n: i32) -> Option<String> {
        self.core.app().ime_text(ime::ime_text(which, n)?)
    }

    /// `[inputType, imeOptions, selStart, selEnd]` of the focused field.
    pub fn editor_info(&self) -> Option<[i32; 4]> {
        let config = self.core.app().input_config()?;
        let (selection, _) = self.core.app().ime_selection()?;
        let (input_type, ime_options) = ime::editor_info(&config);
        // A buffer holds at most 1 MiB, so its offsets fit.
        let offset = |v: usize| i32::try_from(v).unwrap_or(i32::MAX);
        Some([
            input_type,
            ime_options,
            offset(selection.start),
            offset(selection.end),
        ])
    }

    /// One key press (`nativeKey`), whether or not anything is focused.
    ///
    /// `repeat` marks a held key's repeat: Enter and Space click once, arrows and Backspace act on
    /// each. A `soft` keyboard's Up and Down stay in the field, and its Tab moves only between text
    /// inputs.
    ///
    /// Dead keys go through [`DeadKeys`] first. A held accent shows in the field as composing text,
    /// and the character it becomes is committed in its place.
    pub fn key(
        &mut self,
        key_code: i32,
        meta_state: i32,
        unicode_char: i32,
        repeat: bool,
        soft: bool,
    ) -> KeyOutcome {
        if self.accents.dead.held().is_some() && !self.accents.accent_shown(self.core.app()) {
            // The focus moved, or something else finished the composition. The text stays as it is.
            self.accents.forget_accent();
        }
        let field = self.core.app().input_config().is_some();
        let mut wanted = false;
        let handled =
            match self
                .accents
                .dead
                .press(key_code, meta_state, unicode_char, repeat, field)
            {
                DeadStep::Key => self.plain_key(key_code, meta_state, unicode_char, repeat, soft),
                DeadStep::Hold { commit, accent } => {
                    if let Some(c) = commit {
                        wanted |= self.accents.commit_accent(self.core.app_mut(), c);
                    }
                    wanted |= self.accents.show_accent(self.core.app_mut(), accent);
                    true
                }
                DeadStep::Commit(c) => {
                    wanted |= self.accents.commit_accent(self.core.app_mut(), c);
                    true
                }
                DeadStep::AccentThenKey(c) => {
                    wanted |= self.accents.commit_accent(self.core.app_mut(), c);
                    self.plain_key(key_code, meta_state, unicode_char, repeat, soft)
                }
                DeadStep::Cancel => {
                    wanted |= self.accents.clear_accent(self.core.app_mut());
                    true
                }
                DeadStep::Repeat => true,
            };
        wanted |= handled;
        self.want_frame_if(wanted);
        KeyOutcome { handled, wanted }
    }

    /// [`Host::key`] without dead keys.
    fn plain_key(
        &mut self,
        key_code: i32,
        meta_state: i32,
        unicode_char: i32,
        repeat: bool,
        soft: bool,
    ) -> bool {
        // In a field a D-pad's centre goes back to Kotlin, which shows the keyboard, as in
        // Android's `TextView`. As Enter it would type a newline or submit. Kotlin asks
        // `editor_info` before it shows the keyboard, so this asks the same.
        if key_code == ime::KEYCODE_DPAD_CENTER && self.editor_info().is_some() {
            return false;
        }
        let Some((key, mods)) = ime::key(key_code, meta_state, unicode_char) else {
            return false;
        };
        self.core
            .app_mut()
            .key_event(KeyEvent::new(key, mods).with_repeat(repeat).with_soft(soft))
    }

    fn want_frame_if(&mut self, wanted: bool) {
        if wanted {
            self.core.want_frame();
        }
    }

    /// See [`HostCore::paste`].
    pub fn paste(&mut self, text: &[u16]) -> bool {
        self.core.paste(text)
    }

    /// See [`HostCore::copied`].
    pub fn copied(&mut self, serial: i64) -> bool {
        self.core.copied(serial)
    }

    /// The oldest platform request Kotlin has not had yet. `HostActivity` drains them after every
    /// call into the host. After the app's own requests come those for Android's autofill.
    pub fn take_request(&mut self) -> Option<Request> {
        let Some((request, up_ns)) = self.core.next_request() else {
            return self.autofill.next(self.core.app_mut(), self.shown);
        };
        if let PlatformRequest::StartInput { config, .. } = &request {
            self.autofill.started(config);
        }
        let mut encoded = ime::encode(request, self.core.density());
        if encoded.kind == ime::REQUEST_FLING_START {
            encoded.set_number(ime::SLOT_FLING_UP_NS, up_ns);
        }
        Some(encoded)
    }

    /// [`HostCore::foreground`]. The adapter gets the masked tree, and in the background is
    /// replaced by a fresh one.
    pub fn foreground(&mut self, foreground: bool) {
        self.shown.started = foreground;
        self.core.foreground(foreground, &mut self.a11y);
    }

    /// The system's locale after a change. A refused or unread tag changes nothing, so the app
    /// keeps the last good locale. True when a frame is wanted.
    pub fn locale(&mut self, tag: Option<&str>, log: &dyn Fn(&str)) -> bool {
        values::locale(tag, log).is_some_and(|locale| self.core.locale(locale))
    }

    /// The platform's accent after a change. A pair that is not opaque counts as none. True when a
    /// frame is wanted.
    pub fn system_accent(&mut self, argb: values::AccentArgb, log: &dyn Fn(&str)) -> bool {
        let accent = values::accent(argb, log);
        self.core.system_accent(accent)
    }

    /// See [`HostCore::active`] (`onResume` true, `onPause` false).
    pub fn active(&mut self, active: bool) -> bool {
        self.shown.resumed = active;
        self.core.active(active)
    }

    /// See [`HostCore::power_saving`].
    pub fn power_saving(&mut self, saving: bool) -> bool {
        self.core.power_saving(saving)
    }

    /// See [`HostCore::reduce_motion`].
    pub fn reduce_motion(&mut self, reduce: bool) -> bool {
        self.core.reduce_motion(reduce)
    }

    /// `AccessibilityNodeProvider.createAccessibilityNodeInfo`: the node with `virtual_id`, or null
    /// for a bad or unknown id. The first call starts the adapter. After an error a Java exception
    /// may still be pending.
    pub fn a11y_node_info<'l>(
        &mut self,
        env: &mut Env<'l>,
        view: &JObject<'_>,
        virtual_id: i32,
    ) -> JniResult<JObject<'l>> {
        let density = self.core.density();
        self.a11y
            .node_info(self.core.app_mut(), density, env, view, virtual_id)
    }

    /// `AccessibilityNodeProvider.findFocus`: the node with the input focus or TalkBack's cursor,
    /// or null. Errors as in [`Host::a11y_node_info`].
    pub fn a11y_find_focus<'l>(
        &mut self,
        env: &mut Env<'l>,
        view: &JObject<'_>,
        focus_type: i32,
    ) -> JniResult<JObject<'l>> {
        let density = self.core.density();
        self.a11y
            .find_focus(self.core.app_mut(), density, env, view, focus_type)
    }

    /// `AccessibilityNodeProvider.performAction`. False for a bad id, an action the node does not
    /// offer, and one the app refused.
    pub fn a11y_action(
        &mut self,
        virtual_id: i32,
        optimistic: bool,
        action: &PlatformAction,
    ) -> bool {
        // The action may move the caret or the focus.
        let dropped = self.accents.drop_accent(self.core.app_mut());
        self.want_frame_if(dropped);
        let density = self.core.density();
        let (app, frame_due) = self.core.app_and_frame_due();
        self.a11y
            .action(app, density, frame_due, virtual_id, optimistic, action)
    }

    /// [`Host::a11y_action`] with the adapter's part as `perform`.
    #[cfg(test)]
    fn a11y_act(
        &mut self,
        virtual_id: i32,
        optimistic: bool,
        perform: impl FnOnce(
            &mut accesskit_android::Adapter,
            &mut crate::accessibility::Actions<'_>,
            i32,
        ) -> Option<accesskit_android::QueuedEvents>,
    ) -> bool {
        let density = self.core.density();
        let (app, frame_due) = self.core.app_and_frame_due();
        self.a11y
            .act(app, density, frame_due, virtual_id, optimistic, perform)
    }

    /// A hover event in view px, from TalkBack's touch exploration. True when the adapter took it.
    pub fn a11y_hover(&mut self, action: i32, x: f32, y: f32) -> bool {
        let now = self.a11y_now();
        let density = self.core.density();
        self.a11y
            .hover(self.core.app_mut(), density, now, action, x, y)
    }

    /// Accessibility was turned off. See [`A11y::deactivate`].
    pub fn a11y_deactivate(&mut self) {
        self.a11y.deactivate(self.core.app_mut());
    }

    #[cfg(test)]
    pub fn set_a11y_interval_ms(&mut self, ms: i64) {
        self.a11y.set_interval_ms(ms);
    }

    /// The latest frame or pointer time, or `None` while no surface draws. No frame would then come
    /// to send a change that waits, so every change goes at once.
    fn a11y_now(&self) -> Option<i64> {
        self.core
            .frames_come()
            .then(|| self.core.last_frame_ns().max(self.core.last_touch_ns()))
    }

    /// Takes the accessibility events queued since the last call. Raise them only after the borrow
    /// of the host has ended.
    pub fn a11y_events(&mut self) -> Vec<accesskit_android::QueuedEvents> {
        let now = self.a11y_now();
        let density = self.core.density();
        self.a11y.take_events(self.core.app_mut(), density, now)
    }

    pub fn next_deadline_ns(&self) -> Option<i64> {
        self.core.next_deadline_ns(&self.a11y)
    }

    /// [`HostCore::frame_at`] with TalkBack's adapter. A frame at another time than the vsync
    /// callback's, such as a deadline frame, has no wanted present time.
    pub fn frame(&mut self, now_ns: i64) -> bool {
        let desired_present_ns = self.vsync.take_for(now_ns);
        let wanted = self
            .core
            .frame_at(now_ns, &mut self.a11y, desired_present_ns);
        self.autofill.moving = wanted;
        wanted
    }

    /// See [`HostCore::trim_memory`].
    pub fn trim_memory(&mut self, level: i32) -> bool {
        self.core.trim_memory(level)
    }
}

impl Accents {
    /// Shows `accent` as the focused field's composing text, after finishing the keyboard's own
    /// composition. True when the field changed.
    fn show_accent(&mut self, app: &mut App, accent: char) -> bool {
        let composing = app
            .ime_selection()
            .is_some_and(|(s, _)| s.composing.is_some());
        let mut wanted = composing && app.ime_edit(ImeEdit::FinishComposing);
        wanted |= app.ime_edit(ImeEdit::Compose {
            text: with_encoded(accent, str::to_owned),
            cursor: 1,
        });
        let revision = app.ime_revision();
        self.dead_at = app.ime_selection().and_then(|(s, len_utf16)| {
            Some(AccentAt {
                range: s.composing?,
                len_utf16,
                revision: revision?,
            })
        });
        wanted
    }

    /// Commits `c` in place of the shown accent. True when the field changed.
    fn commit_accent(&mut self, app: &mut App, c: char) -> bool {
        with_encoded(c, |text| self.replace_accent(app, text))
    }

    /// Takes the shown accent out of the field. True when the field changed.
    fn clear_accent(&mut self, app: &mut App) -> bool {
        self.replace_accent(app, "")
    }

    /// Puts `text` in place of the shown accent. If the keyboard has marked a region of its own
    /// since, that region comes back afterwards, moved for the change in length. True when the
    /// field changed.
    fn replace_accent(&mut self, app: &mut App, text: &str) -> bool {
        let Some(at) = self.dead_at.take() else {
            return false;
        };
        let theirs = app
            .ime_selection()
            .and_then(|(s, _)| s.composing)
            .filter(|&r| r != at.range);
        let mut wanted = theirs.is_some() && app.ime_edit(ImeEdit::FinishComposing);
        let composing = app
            .ime_selection()
            .is_some_and(|(s, _)| s.composing == Some(at.range));
        if !composing {
            let (start, end) = at.range;
            wanted |= app.ime_edit(ImeEdit::ComposeRegion { start, end });
        }
        wanted |= app.ime_edit(ImeEdit::Commit {
            text: text.to_owned(),
            cursor: 1,
        });
        if let Some((start, end)) = theirs {
            let (a, b) = at.range;
            let removed = (b - a).saturating_sub(text.encode_utf16().count());
            // The accent is one unit, so neither end can fall inside it.
            let moved = |p: usize| if p >= b { p - removed } else { p };
            wanted |= app.ime_edit(ImeEdit::ComposeRegion {
                start: moved(start),
                end: moved(end),
            });
        }
        wanted
    }

    /// Whether the held accent still shows where it was put. The keyboard may have finished it or
    /// marked a region around it. The revision catches app code that rewrote the field to the same
    /// length. A secret's text cannot be read back, so there the place alone counts.
    fn accent_shown(&self, app: &App) -> bool {
        let (Some(at), Some(accent)) = (self.dead_at, self.dead.held()) else {
            return false;
        };
        if app.ime_revision() != Some(at.revision) {
            return false;
        }
        let Some((s, len_utf16)) = app.ime_selection() else {
            return false;
        };
        if s.start != at.range.1 || s.end != at.range.1 || len_utf16 != at.len_utf16 {
            return false;
        }
        let secret = app
            .input_config()
            .is_some_and(|c| matches!(c.kind, InputKind::Secret { .. }));
        secret
            || app
                .ime_text(ImeText::Before(1))
                .is_some_and(|before| before.chars().eq(std::iter::once(accent)))
    }

    /// Ends a held dead key and leaves the field as it is.
    fn forget_accent(&mut self) {
        self.dead.forget();
        self.dead_at = None;
    }
}

impl AccentHold for Accents {
    /// For anything but typing that may move the caret or the focus: a touch Down, a back, an
    /// accessibility action. A touch Cancel settles the accent instead, as it also comes when the
    /// notification shade is pulled down.
    fn drop_accent(&mut self, app: &mut App) -> bool {
        if self.dead.held().is_none() {
            return false;
        }
        let shown = self.accent_shown(app);
        let wanted = shown && self.clear_accent(app);
        self.forget_accent();
        wanted
    }

    /// Finishes only the accent's own composition. One the keyboard marked stays for its next edit.
    fn settle_accent(&mut self, app: &mut App) -> bool {
        if self.dead.held().is_none() {
            return false;
        }
        let shown = self.accent_shown(app);
        let ours = self.dead_at.is_some_and(|at| {
            app.ime_selection()
                .is_some_and(|(s, _)| s.composing == Some(at.range))
        });
        self.forget_accent();
        shown && ours && app.ime_edit(ImeEdit::FinishComposing)
    }
}

/// Runs `f` with `c` as text in a stack buffer that is wiped afterwards. The character may belong
/// to a password, and `char::to_string` would leave a copy on the heap.
fn with_encoded<R>(c: char, f: impl FnOnce(&str) -> R) -> R {
    let mut buffer = Zeroizing::new([0_u8; 4]);
    f(c.encode_utf8(&mut *buffer))
}

#[cfg(test)]
mod tests;
