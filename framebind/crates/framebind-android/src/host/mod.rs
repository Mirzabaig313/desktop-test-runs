//! Android's UI-thread host: the platform-free core ([`HostCore`]) with what only Android has,
//! TalkBack's adapter, a hardware keyboard's dead keys and the platform's flings.
//!
//! Everything from Kotlin arrives here as plain numbers and is checked before it reaches the
//! app: the Kotlin side is untrusted input.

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

/// Android's host: the [`HostCore`] and what only Android adds to it.
pub struct Host {
    core: HostCore,
    /// The platform's fling limits as Kotlin last sent them; `None` until it does (the spline).
    fling_px: Option<FlingLimitsPx>,
    /// The fling curve the app chose ([`AppConfig::with_fling_curve`]).
    fling_choice: FlingCurve,
    /// TalkBack's adapter and the events it queued.
    a11y: A11y,
    /// A hardware keyboard's held dead key and where its accent shows.
    accents: Accents,
    /// What the vsync callback keeps for the next frame: its wanted present time
    /// ([`Host::frame`]). Shared with the callback (`jni_exports::choreographer`).
    vsync: Arc<VsyncSlot>,
    /// What Android's autofill was told about the hinted fields.
    autofill: autofill::Autofill,
    /// Whether the activity is started ([`Host::foreground`]; true until it says otherwise) and
    /// resumed ([`Host::active`]; false until it says so).
    shown: autofill::Shown,
    /// The lab's log of system Back.
    #[cfg(feature = "lab")]
    back_log: back_log::BackLog,
}

/// A hardware keyboard's held dead key, and where the accent it stands for shows.
#[derive(Default)]
struct Accents {
    /// A hardware keyboard's held dead key.
    dead: DeadKeys,
    /// Where the held accent shows (see [`AccentAt`]).
    dead_at: Option<AccentAt>,
}

/// Where a held accent was put in the focused field, to tell whether it is still there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AccentAt {
    /// Its range in UTF-16 units: one unit, the composing range it was shown as.
    range: (usize, usize),
    /// The field's length in UTF-16 units just after it was shown.
    len_utf16: usize,
    /// The field's buffer revision just after it was shown ([`App::ime_revision`]): any
    /// change of the text since moves it on.
    revision: u64,
}

/// What [`Host::key`] did with a key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyOutcome {
    /// The app took the key; otherwise it goes on to the platform.
    pub handled: bool,
    /// A frame is wanted: the key was handled, or a held accent went into the text first.
    pub wanted: bool,
}

impl KeyOutcome {
    /// As `nativeKey` answers: [`ime::KEY_HANDLED`] and [`ime::KEY_FRAME`] bits.
    pub fn bits(self) -> i32 {
        let handled = if self.handled { ime::KEY_HANDLED } else { 0 };
        let frame = if self.wanted { ime::KEY_FRAME } else { 0 };
        handled | frame
    }
}

impl Host {
    /// A host running `config`'s app, which is built here, with `fonts` (see
    /// [`HostCore::new`]).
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

    /// The slot the vsync callback keeps the next frame's present time in; the callback holds
    /// another reference to it.
    pub(crate) fn vsync_slot(&self) -> Arc<VsyncSlot> {
        Arc::clone(&self.vsync)
    }

    /// The platform-free core, for the calls that need no Android state.
    pub(crate) fn core_mut(&mut self) -> &mut HostCore {
        &mut self.core
    }

    /// See [`HostCore::set_frame_stats_logged`].
    pub fn set_frame_stats_logged(&mut self, on: bool) {
        self.core.set_frame_stats_logged(on);
    }

    /// See [`HostCore::plugin_native`].
    pub fn plugin_native(&self) -> std::sync::Arc<QueueNative> {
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

    /// [`HostCore::config`], and on a density change the platform's flings are converted again
    /// ([`fling::rescale_host_flings`]) between the density step and the font and dark steps.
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

    /// [`HostCore::touch`], with the held dead key.
    pub fn touch(&mut self, sample: PointerSample) -> bool {
        self.core.touch(sample, &mut self.accents)
    }

    /// [`HostCore::back`], with the held dead key.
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

    /// One keyboard call (`nativeImeEdit`): `op` is an `ime::OP_*` code, `text` the UTF-16 of
    /// a commit or compose, `a` and `b` its numbers (see [`ime::ime_edit`]). A bad value
    /// rejects the whole call, which then changes nothing. Returns true when a frame is
    /// wanted (a field took the call).
    pub fn ime_edit(&mut self, op: i32, text: Option<&[u16]>, a: i32, b: i32) -> bool {
        let Some(edit) = ime::ime_edit(op, text, a, b) else {
            return false;
        };
        // The keyboard computed this edit against the text it was told of, the shown accent
        // included, so the accent stays in the text. A commit or compose replaces it (it is
        // the composition); any other edit gets it as plain text first, so a Backspace
        // (`deleteSurroundingText(1, 0)`) takes the accent, not the character before it.
        // Finishing the composition keeps the accent held: it still combines with the next
        // key (see `accent_shown`).
        // Marking a composing region (Gboard marks the word before the caret after a
        // selection change) changes neither the text nor the caret, so it keeps it held too.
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

    /// A keyboard text query (`nativeImeText`; see [`ime::ime_text`]). `None` without a
    /// focused field, for a bad value, and for `Selected` with nothing selected. A secret
    /// answers `•` per UTF-16 unit.
    pub fn ime_text(&self, which: i32, n: i32) -> Option<String> {
        self.core.app().ime_text(ime::ime_text(which, n)?)
    }

    /// `[inputType, imeOptions, selStart, selEnd]` for the focused field's `EditorInfo`, or
    /// `None` without one.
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

    /// One key press (`nativeKey`; see [`ime::key`] and [`App::key_event`]), whether or not
    /// anything is focused. `repeat` is a held key's repeat (`KeyEvent.getRepeatCount() > 0`):
    /// a held Enter or Space clicks once, arrows and Backspace act on each. `soft` is a soft
    /// keyboard's key (`FLAG_SOFT_KEYBOARD`, or one from `RustInputConnection.sendKeyEvent`):
    /// its Up and Down stay in the field, its Tab moves only between text inputs.
    ///
    /// Handled when the app took it: an edit or caret move in the focused field, Tab and
    /// Shift+Tab moving the focus (from nothing focused too), the arrows moving it off a field
    /// or out of a one-line one, Enter, Space or a D-pad's centre clicking the focused control,
    /// the context-menu key (Menu, Shift+F10) reaching an `on_context_key` handler, any key but
    /// Tab that a key claim (`BuildCx::on_key`) takes. Not handled leaves it to the platform:
    /// Back, Escape unless a claim takes it, unknown keys, any key while nothing is focusable,
    /// and a D-pad's centre in a field (Kotlin shows the keyboard). An Escape a claim takes is
    /// handled, so the platform's Back does not follow it.
    ///
    /// Dead keys go through [`DeadKeys`] first. A held accent shows in the field as composing
    /// text (`setComposingText`), and the character it becomes is committed in its place.
    /// When the accent goes in on its own before a key the app does not take (Escape), the
    /// key is still not handled, but a frame is wanted for the accent.
    pub fn key(
        &mut self,
        key_code: i32,
        meta_state: i32,
        unicode_char: i32,
        repeat: bool,
        soft: bool,
    ) -> KeyOutcome {
        if self.accents.dead.held().is_some() && !self.accents.accent_shown(self.core.app()) {
            // The field lost the accent behind our back (the focus moved, or something else
            // finished its composition): what is left of it stays as it is.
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

    /// A key without dead-key handling: see [`Host::key`].
    fn plain_key(
        &mut self,
        key_code: i32,
        meta_state: i32,
        unicode_char: i32,
        repeat: bool,
        soft: bool,
    ) -> bool {
        // In a field, a D-pad's centre shows the keyboard (Kotlin does that on false), as in
        // Android's `TextView`; as Enter it would type a newline or submit.
        // The same test as `editor_info` (what Kotlin asks before showing the keyboard), so the
        // press is never left to neither side.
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

    /// Asks for a frame when `wanted`.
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

    /// The oldest platform request Kotlin has not had yet, or `None`, encoded for Kotlin
    /// ([`ime::encode`]). `HostActivity` drains them after every call into the host, a frame
    /// included (a clipboard clear comes from a timer).
    ///
    /// A fling start carries, as its fourth number ([`ime::SLOT_FLING_UP_NS`]), the time
    /// [`HostCore::next_request`] gives it.
    ///
    /// After the app's last request come those for Android's autofill, which the host makes
    /// itself ([`autofill`]): none unless a hinted field has had the focus.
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

    /// [`HostCore::foreground`], with TalkBack's adapter: the masked tree reaches it, and a
    /// move to the background replaces it by a fresh one.
    pub fn foreground(&mut self, foreground: bool) {
        self.shown.started = foreground;
        self.core.foreground(foreground, &mut self.a11y);
    }

    /// The system's locale after a change (`nativeLocale`): `tag` as Rust read it, checked by
    /// [`values::locale`]. A tag it refuses logs one fixed line to `log` and changes nothing,
    /// so the app keeps the last good locale; an unread tag (`None`) changes nothing either.
    /// True when a frame is wanted ([`HostCore::locale`]).
    pub fn locale(&mut self, tag: Option<&str>, log: &dyn Fn(&str)) -> bool {
        values::locale(tag, log).is_some_and(|locale| self.core.locale(locale))
    }

    /// The platform's accent after a change (`nativeSystemAccent`), checked by
    /// [`values::accent`]: a pair that is not opaque logs one fixed line to `log` and is
    /// written as none. True when a frame is wanted ([`HostCore::system_accent`]).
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

    /// `AccessibilityNodeProvider.createAccessibilityNodeInfo` for the host view `view`: the
    /// node with `virtual_id`, or null for an id that is bad or unknown. The first call starts
    /// the adapter, which then gets every change of the tree. An error when a JNI call failed,
    /// with a Java exception possibly still pending.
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

    /// `AccessibilityNodeProvider.findFocus`: the node with the input focus or TalkBack's
    /// cursor, or null for none or an unknown `focus_type`. An error as for
    /// [`Host::a11y_node_info`].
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

    /// `AccessibilityNodeProvider.performAction`'s answer: true when the action was carried
    /// out, false for a bad id, an action the node does not offer, or one the app refused.
    pub fn a11y_action(
        &mut self,
        virtual_id: i32,
        optimistic: bool,
        action: &PlatformAction,
    ) -> bool {
        // An action may move the caret or the focus: a held accent goes.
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

    /// A hover event in view px (TalkBack's touch exploration; `action` is a `MotionEvent`
    /// hover action). True when the adapter took it, so the view must not handle it.
    pub fn a11y_hover(&mut self, action: i32, x: f32, y: f32) -> bool {
        let now = self.a11y_now();
        let density = self.core.density();
        self.a11y
            .hover(self.core.app_mut(), density, now, action, x, y)
    }

    /// Accessibility was turned off (`AccessibilityManager`'s state): see
    /// [`A11y::deactivate`]. The adapter, with its copy of everything on screen, is dropped for
    /// a fresh one (same interval, data-sensitive as ever), and the app drops (and wipes) its
    /// announcements, waiting or shown. No tree is built until a service asks for a node again.
    pub fn a11y_deactivate(&mut self) {
        self.a11y.deactivate(self.core.app_mut());
    }

    /// Sets how long routine accessibility changes wait while things move (see [`A11y`]);
    /// [`framebind_host::accessibility_pacing::DEFAULT_INTERVAL_MS`] until set.
    #[cfg(test)]
    pub fn set_a11y_interval_ms(&mut self, ms: i64) {
        self.a11y.set_interval_ms(ms);
    }

    /// The time accessibility changes are timed by: the latest frame or pointer event time (both
    /// on the frame clock), or `None` while no surface draws, so no frame would come to send a
    /// change that waited (then every change goes at once).
    fn a11y_now(&self) -> Option<i64> {
        self.core
            .frames_come()
            .then(|| self.core.last_frame_ns().max(self.core.last_touch_ns()))
    }

    /// The accessibility events queued since the last call, by any call into the host (a
    /// frame included). `nativeA11yFlush` raises them after the host borrow has ended.
    pub fn a11y_events(&mut self) -> Vec<accesskit_android::QueuedEvents> {
        let now = self.a11y_now();
        let density = self.core.density();
        self.a11y.take_events(self.core.app_mut(), density, now)
    }

    /// [`HostCore::next_deadline_ns`], with the deadline of an accessibility change TalkBack's
    /// adapter holds back ([`A11y::deadline_ns`]).
    pub fn next_deadline_ns(&self) -> Option<i64> {
        self.core.next_deadline_ns(&self.a11y)
    }

    /// [`HostCore::frame_at`], with TalkBack's adapter: its sync follows the frame. The present
    /// time is the one the vsync callback kept for the frame at `now_ns`, when it kept one for
    /// that frame; a frame of another time (a deadline frame) sends none, and the kept time is
    /// cleared either way ([`VsyncSlot::take_for`]).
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
    /// Shows a newly held `accent` as the focused field's composing text, after finishing any
    /// composition the keyboard had going (its text stays). True when the field changed.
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

    /// Puts `text` in place of the shown accent, and forgets where it was. When the accent is
    /// not the composition (the keyboard finished it, or marked a region of its own), it is
    /// made the composition for the replacement, and the keyboard's region comes back after
    /// it, moved for the change in length. True when the field changed.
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
            // The accent is one unit, so no end falls inside it: one after it moves with the
            // change, one before it stays.
            let moved = |p: usize| if p >= b { p - removed } else { p };
            wanted |= app.ime_edit(ImeEdit::ComposeRegion {
                start: moved(start),
                end: moved(end),
            });
        }
        wanted
    }

    /// Whether the held accent still shows where it was put: the field's text has not
    /// changed since (its buffer revision is the same, so app code that rewrote the field is
    /// caught even at the same length with the caret in the same place), the caret is just
    /// after it, and, outside a secret (whose text never comes back), the unit before the
    /// caret is the accent. It may be the composition, or inside one the keyboard marked, or
    /// the keyboard may have finished it: it is held in each case.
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

    /// Ends a held dead key, leaving whatever the field shows of it.
    fn forget_accent(&mut self) {
        self.dead.forget();
        self.dead_at = None;
    }
}

impl AccentHold for Accents {
    /// Ends a held dead key and takes its accent out of the field while it still shows there.
    /// For a touch Down, a back and an accessibility action: anything that may move the caret
    /// or the focus by other means than typing. (A touch Cancel, which also comes when the
    /// window loses the focus, as when the notification shade is pulled down, keeps the accent
    /// as typed text instead: see [`Accents::settle_accent`].) True when the field changed.
    fn drop_accent(&mut self, app: &mut App) -> bool {
        if self.dead.held().is_none() {
            return false;
        }
        let shown = self.accent_shown(app);
        let wanted = shown && self.clear_accent(app);
        self.forget_accent();
        wanted
    }

    /// Ends a held dead key and keeps its accent as typed text. Only its own composition is
    /// finished; one the keyboard marked stays for the keyboard's edit that follows. True when
    /// the field changed.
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

/// Runs `f` with `c` as text in a stack buffer, which is wiped when `f` returns or unwinds:
/// a hardware keyboard's dead key and the character it becomes may be typed into a password,
/// and a `char::to_string` would leave an unwiped heap copy of it.
fn with_encoded<R>(c: char, f: impl FnOnce(&str) -> R) -> R {
    let mut buffer = Zeroizing::new([0_u8; 4]);
    f(c.encode_utf8(&mut *buffer))
}

#[cfg(test)]
mod tests;
