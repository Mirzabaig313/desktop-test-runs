//! The wipe for an app's lock, a sign-out and a move to the background: what the app has
//! shown is wiped from the caches the framework keeps, and the host is asked to purge the
//! renderer. App code asks for it with [`wipe_sensitive`]; a host calls
//! [`App::wipe_sensitive`] for a lock, and [`App::wipe_text`] with
//! [`App::release_pictures`] for the background.

use std::cell::Cell;

use super::App;
use crate::Scene;
use crate::element::wipe;
use crate::reactive::extension;
use crate::text_input::{ImeEdit, PlatformRequest};
use zeroize::Zeroizing;
// Named only by the doc links.
#[cfg(doc)]
use crate::{Runtime, TextPainter};

/// The [`wipe_sensitive`] request, kept in the runtime so a handler, an effect, a timer or a
/// plugin callback can make it.
#[derive(Default)]
pub(super) struct WipeAsked(Cell<bool>);

#[cfg(test)]
thread_local! {
    /// How many recycled scenes [`App::wipe_spare_scene`] wiped on this thread.
    pub(super) static SCENE_WIPES: Cell<usize> = const { Cell::new(0) };
}

/// Wipes what the app has shown, for a lock or a sign-out made in app code: as
/// [`App::wipe_sensitive`] does (laid-out text, glyph atlases, accessibility copies, the
/// scenes the app holds or gets back before its next paint, every picture and its kept bytes),
/// and the host is asked to purge the renderer.
///
/// A lock handler replaces what is shown with the lock screen in the same flush (a root that
/// switches on a signal), then calls this. A change that keeps the old screen in the tree for
/// a while does not qualify: a navigator push keeps the screen below on its stack and draws it
/// while the new one slides in, as does any animated change, so the frames after the wipe lay
/// that screen's text out again.
///
/// It runs when the call into the app that ran the current handler, effect, timer or plugin
/// callback has flushed: the effects that handler woke (the move to the lock screen among
/// them) run first. A request from a timer, a ticker or a plugin callback that a frame runs is
/// done before that frame lays anything out. A request made while a frame lays out or paints
/// (an effect of a [frame signal](crate::BuildCx::frame_signal), a reveal handler), and one
/// whose call panicked, wait: the next call into the app that runs app code does it when that
/// call has flushed, or the next frame, which is wanted, does it before its layout, whichever
/// comes first. More calls before the wipe runs add nothing. The next frame lays out what is on
/// screen again. The call itself allocates nothing.
///
/// # Panics
///
/// Outside [`Runtime::enter`].
pub fn wipe_sensitive() {
    extension::<WipeAsked>().0.set(true);
}

impl App {
    /// Wipes what the app has shown, for the lock path and a sign-out: [`App::wipe_text`],
    /// then [`App::release_pictures`] with `false`, whatever the app's keep switch
    /// ([`App::set_keep_pictures_in_background`]): every picture leaves the GPU, every running
    /// decode is cancelled, and every picture's key, pixels and kept encoded bytes drop, wiped.
    /// The app's own image handles live on, so the next draw after the lock decodes again from
    /// each handle's source. A request from [`wipe_sensitive`] that waits is done by this call.
    pub fn wipe_sensitive(&mut self) {
        self.wipe_asked.0.set(false);
        self.wipe_text();
        self.release_pictures(false);
    }

    /// Wipes the text the app has shown, for the move to the background, whose pictures go
    /// through [`App::release_pictures`] on their own terms. It drops, wiping what holds text,
    /// the text part of what [`App::clear_text_caches`] does: the painter's shaped
    /// paragraphs and both glyph atlases, with a clear queued for each GPU texture ([`TextPainter::wipe`]), every element's cached layouts, the text
    /// inputs' values kept for the accessibility tree, the [announcements](crate::announce),
    /// the room the paint walk keeps, and the recycled scene the app holds, overwritten first
    /// ([`Scene::wipe`]). It also drops each editor's last painted layout and the text runs of
    /// the last accessibility tree, replaces the tables that keyed what was shown (glyphs,
    /// paragraph hashes, the accessibility values) with new ones so the old ones are freed,
    /// overwrites every scene the renderer gives back ([`App::recycle_scene`]) until the next
    /// frame paints, and asks the host for a renderer purge ([`App::take_purge_request`]),
    /// which covers the scenes the renderer still holds. A request from [`wipe_sensitive`]
    /// that waits stays: it is a lock's, and the next [`App::wipe_sensitive`] does it.
    ///
    /// Nothing on screen changes: the next frame, which is wanted, lays every text out again.
    /// Until it paints, an editor's position queries answer as before its first paint
    /// (`None`), and an accessibility action on a text position is refused. The app's own
    /// state is not touched: signals, buffers, the geometry an editor published, and the
    /// pictures.
    pub fn wipe_text(&mut self) {
        self.drop_text_caches();
        self.tree.borrow_mut().forget_painted_layouts();
        // A new table: a cleared one keeps its keys and the runs' headers in its memory.
        drop(std::mem::take(&mut self.a11y_texts));
        self.wiped_since_paint = true;
        self.purge_asked = true;
    }

    /// Whether a wipe ([`App::wipe_sensitive`], [`App::wipe_text`], or [`wipe_sensitive`] in
    /// app code) or an [`App::release_pictures`] that queued a release asked for a renderer
    /// purge since the last call: true once, as the call clears it.
    /// [`App::clear_text_caches`] asks for none. The host sends the purge to its renderer
    /// after it has submitted the next frame, so the frame that follows the wipe (a lock
    /// screen) is in place first.
    pub fn take_purge_request(&mut self) -> bool {
        std::mem::take(&mut self.purge_asked)
    }

    /// Runs the wipe a [`wipe_sensitive`] call asked for, if one waits: the last step of each
    /// call into the app that runs app code, and the step of [`App::frame`] after its
    /// deliveries, timers and tickers, before its layout.
    pub(super) fn wipe_if_asked(&mut self) {
        if self.wipe_waits() {
            self.wipe_sensitive();
        }
    }

    /// [`App::flush`], then [`App::wipe_if_asked`].
    pub(super) fn flush_then_wipe(&mut self) {
        self.flush();
        self.wipe_if_asked();
    }

    /// Whether a [`wipe_sensitive`] request waits: a frame is wanted for it.
    pub(super) fn wipe_waits(&self) -> bool {
        self.wipe_asked.0.get()
    }

    /// Wipes the text of every request the host has not taken: a copy of a revealed secret
    /// queued just before the app closed.
    pub(super) fn wipe_queued_copies(&self) {
        for request in self.outbox.take() {
            if let PlatformRequest::Copy { mut text, .. } = request {
                wipe(&mut text);
            }
        }
    }

    /// Overwrites the recycled scene ([`Scene::wipe`]) and drops it: its memory still holds the
    /// glyph instances of the frames it held.
    pub(super) fn wipe_spare_scene(&mut self) {
        if let Some(mut scene) = self.spare_scene.take() {
            wipe_scene(&mut scene);
        }
    }

    /// Empties a scene the renderer gave back: overwrites it ([`Scene::wipe`]) when a wipe ran
    /// and no frame has been painted since, as it was drawn before the wipe; otherwise only
    /// clears it, which keeps a steady frame's cost.
    pub(super) fn empty_returned_scene(&self, scene: &mut Scene) {
        if self.wiped_since_paint {
            wipe_scene(scene);
        } else {
            scene.clear();
        }
    }
}

/// Wipes the text of a keyboard edit the app drops because no field has the keyboard (the
/// field closed a moment ago, or a secret one lost the focus): it may be a password.
pub(super) fn wipe_dropped_edit(edit: ImeEdit) {
    if let ImeEdit::Commit { mut text, .. } | ImeEdit::Compose { mut text, .. } = edit {
        wipe(&mut text);
    }
}

/// Runs `f` with `c` as text in a stack buffer, which is wiped when `f` returns or unwinds: a
/// hardware key's character may be typed into a password, and an unwiped stack slot would keep
/// it. Only that slot: the character also passes through stack slots of its caller (the key
/// event, the JNI arguments) that this does not reach.
pub(super) fn with_encoded<R>(c: char, f: impl FnOnce(&str) -> R) -> R {
    let mut buffer = Zeroizing::new([0_u8; 4]);
    f(c.encode_utf8(&mut *buffer))
}

/// [`Scene::wipe`], counted for the tests.
fn wipe_scene(scene: &mut Scene) {
    scene.wipe();
    #[cfg(test)]
    SCENE_WIPES.with(|w| w.set(w.get() + 1));
}
