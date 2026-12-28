//! The wipe for an app's lock, a sign-out and a move to the background. It clears what the app has
//! shown from the caches the framework keeps and asks the host to purge the renderer.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{App, both};
use crate::Scene;
use crate::element::wipe;
use crate::reactive::extension;
use crate::text_input::{ImeEdit, wipe_request};
use zeroize::Zeroizing;

#[cfg(doc)]
use crate::Runtime;

/// A waiting [`wipe_sensitive`] request.
#[derive(Default)]
pub(super) struct WipeAsked(Cell<bool>);

#[cfg(test)]
thread_local! {
    /// Recycled scenes wiped on this thread.
    pub(super) static SCENE_WIPES: Cell<usize> = const { Cell::new(0) };
}

/// Wipes what the app has shown, for a lock or a sign-out: laid-out text, glyph atlases,
/// accessibility copies, recycled scenes, and every picture with its kept bytes. Also asks the host
/// to purge the renderer.
///
/// First replace what is shown with the lock screen in the same flush, for example with a root that
/// switches on a signal. A navigator push or an animated change is not enough: the old screen stays
/// in the tree for a while, and the next frames lay its text out again.
///
/// The wipe runs once the current handler, effect, timer or callback has returned and the effects
/// it woke have run, also when one of them panics. A request made while a frame lays out or paints
/// waits for the next frame or the next call into the app, whichever comes first.
///
/// It does not reach the app's own state: signals, buffers and [`app_local`](crate::app_local)
/// values.
///
/// # Panics
///
/// Outside [`Runtime::enter`].
pub fn wipe_sensitive() {
    extension::<WipeAsked>().0.set(true);
}

impl App {
    /// Clears the caches of laid-out text and evicts the pictures the last frame did not draw, for
    /// memory pressure. Everything that held text is wiped. Also drops waiting
    /// [announcements](crate::announce) and the encoded picture bytes kept for the background
    /// ([`App::set_keep_pictures_in_background`]).
    ///
    /// Nothing on screen changes. The next frame, which is wanted, lays the text out again. An
    /// editor keeps its last painted layout for its caret queries. Asks for no renderer purge.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn clear_text_caches(&mut self) {
        self.drop_text_caches();
        self.images.trim();
    }

    /// The part of [`App::clear_text_caches`] that [`App::wipe_text`] shares.
    fn drop_text_caches(&mut self) {
        self.drop_announcements();
        self.wipe_spare_scene();
        // The hit list keeps its entries: input needs them until the next paint.
        self.walk.release();
        self.spare_hits = Vec::new();
        self.hits.shrink_to_fit();
        drop(self.ticker_calls.take());
        drop(self.edit_geometry.take());
        self.text.wipe();
        // A new table: a cleared one keeps the values' headers, which tell their lengths.
        drop(std::mem::take(self.a11y_cache.get_mut()));
        self.tree.borrow_mut().relayout_text();
    }

    /// Wipes what the app has shown, for a lock and a sign-out: [`App::wipe_text`], then
    /// [`App::release_pictures`] with `false`. Every picture's pixels and kept bytes are dropped,
    /// whatever [`App::set_keep_pictures_in_background`] says. The app's image handles stay valid
    /// and decode again from their source.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn wipe_sensitive(&mut self) {
        self.wipe_asked.0.set(false);
        self.wipe_text();
        self.release_pictures(false);
    }

    /// Wipes the text the app has shown, for the move to the background. Pictures go through
    /// [`App::release_pictures`].
    ///
    /// Wipes laid-out text, both glyph atlases, the accessibility copies, the
    /// [announcements](crate::announce) and the recycled scene, overwrites every scene the renderer
    /// gives back until the next frame paints, and asks for a renderer purge
    /// ([`App::take_purge_request`]). A waiting [`wipe_sensitive`] request stays waiting.
    ///
    /// Nothing on screen changes. The next frame, which is wanted, lays the text out again. Until
    /// then an editor's position queries answer `None`, and accessibility actions on a text
    /// position are refused. The app's own state is not touched: signals, buffers, and the geometry
    /// an editor published.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn wipe_text(&mut self) {
        self.drop_text_caches();
        self.tree.borrow_mut().forget_painted_layouts();
        // A new table: a cleared one keeps its keys and the runs' headers.
        drop(std::mem::take(&mut self.a11y_texts));
        self.wiped_since_paint = true;
        self.purge_asked = true;
    }

    /// Whether a wipe or a picture release has asked for a renderer purge since the last call. The
    /// host sends the purge after it has submitted the next frame, so that the lock screen is in
    /// place first.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_purge_request(&mut self) -> bool {
        std::mem::take(&mut self.purge_asked)
    }

    /// Runs the wipe a [`wipe_sensitive`] call asked for. The last step of each call into the app
    /// that runs app code, and a step of [`App::frame`] before its layout.
    pub(super) fn wipe_if_asked(&mut self) {
        if self.wipe_waits() {
            self.wipe_sensitive();
        }
    }

    pub(super) fn flush_then_wipe(&mut self) {
        self.run_then_wipe(|app| app.flush());
    }

    pub(super) fn finish_then_wipe<R>(&mut self, ran: std::thread::Result<R>) -> R {
        self.run_then_wipe(|app| app.flush_then_finish(ran))
    }

    /// Runs `run`, then follows the app's choice for a capture, then wipes if asked, and only then
    /// raises the first panic: a lock whose handler panics still wipes, and a stricter choice still
    /// hides.
    pub(super) fn run_then_wipe<R>(&mut self, run: impl FnOnce(&mut App) -> R) -> R {
        let ran = catch_unwind(AssertUnwindSafe(|| run(self)));
        let followed = self.follow_then_wipe();
        let (value, ()) = both(ran, followed).unwrap_or_else(|panic| resume_unwind(panic));
        value
    }

    // Not generic, so that it is compiled once and not for every call into the app.
    #[inline(never)]
    fn follow_then_wipe(&mut self) -> std::thread::Result<()> {
        let followed = catch_unwind(AssertUnwindSafe(|| self.follow_capture_choice()));
        self.wipe_if_asked();
        followed
    }

    /// Whether a [`wipe_sensitive`] request waits. A frame is wanted for it.
    pub(super) fn wipe_waits(&self) -> bool {
        self.wipe_asked.0.get()
    }

    /// Wipes the text of every request the host has not taken: a copied secret, a link or a shared
    /// text.
    pub(super) fn wipe_queued_copies(&self) {
        for request in self.outbox.take() {
            wipe_request(request);
        }
    }

    /// Wipes and drops the recycled scene, whose memory still holds glyph instances.
    pub(super) fn wipe_spare_scene(&mut self) {
        if let Some(mut scene) = self.spare_scene.take() {
            wipe_scene(&mut scene);
        }
    }

    /// Empties a scene the renderer gave back. It is overwritten only when it was drawn before the
    /// last wipe.
    pub(super) fn empty_returned_scene(&self, scene: &mut Scene) {
        if self.wiped_since_paint {
            wipe_scene(scene);
        } else {
            scene.clear();
        }
    }
}

/// Wipes the text of a keyboard edit that no field takes. It may be a password.
pub(super) fn wipe_dropped_edit(edit: ImeEdit) {
    if let ImeEdit::Commit { mut text, .. } | ImeEdit::Compose { mut text, .. } = edit {
        wipe(&mut text);
    }
}

/// Runs `f` with `c` as text in a stack buffer that is wiped afterwards. The character may belong
/// to a password. Copies in the caller's stack slots are not reached.
pub(super) fn with_encoded<R>(c: char, f: impl FnOnce(&str) -> R) -> R {
    let mut buffer = Zeroizing::new([0_u8; 4]);
    f(c.encode_utf8(&mut *buffer))
}

fn wipe_scene(scene: &mut Scene) {
    scene.wipe();
    #[cfg(test)]
    SCENE_WIPES.with(|w| w.set(w.get() + 1));
}
