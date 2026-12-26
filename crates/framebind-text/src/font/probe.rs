//! The font model a [`super::Font`] keeps, the one way to call into it, and the load probe.
//!
//! read-fonts builds its caches inside the model when they are first used, so a hostile table
//! can make any call panic, not only the build. Every call runs in `catch_unwind`, and a call
//! that panics retires the font: its model and weight instances are dropped, a half-filled
//! cache is never read again, and every later call answers `None` without parsing anything.
//!
//! `AssertUnwindSafe` is sound in both places: after a panic the model the call used is dropped and
//! never read again, and the caller of [`Model::call`] or [`Model::call_at`] gets `None`, so it
//! does not use a result the call left half made. What else the call wrote to is made new
//! before its next use: the shaper's kept buffer is cleared, and the outline rasteriser's lists
//! are cleared when its next outline starts (`raster/outline.rs`, `start`), the working memory
//! it lends read-fonts is written by read-fonts before it is read, and the grid an
//! outline is filled in is zeroed first when a fill of it was cut short. With `panic = "abort"` in a profile, `catch_unwind`
//! catches nothing and such a font ends the process; no profile sets it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use read_fonts::model;

use super::FontData;
use crate::shape::plans::ShapePlans;
use crate::unwind::drop_panic_payload;
use crate::weight::Instances;

/// The text the load probe shapes: Latin letters with a common ligature, a space and a digit,
/// so the shaper reads the `cmap`, `GSUB` and `GPOS` paths most text takes.
const PROBE_TEXT: &str = "Afi 1";

/// A font's bytes as read-fonts reads them: each read of a table asks for the slice again
/// through [`FontData::as_bytes`], so an owner whose bytes moved after the pre-pass panics
/// there, inside the call, and the font is retired before a parser sees the moved bytes. A
/// slice read-fonts keeps from an earlier read (a cache it filled) is not checked again.
struct Checked(FontData);

impl AsRef<[u8]> for Checked {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// What a model call may answer: a value that holds nothing of the font's model. The bound on
/// [`Model::call`] and [`Model::call_at`] keeps a clone of the model (or of an instance) out of
/// the answer, so retiring a font drops every handle on its model. A shaper font borrows the
/// model the call lends, so it cannot leave the call in any case. The bound checks only the
/// answer: a closure must not store a clone of the model in anything it captures either, and
/// no caller does.
pub(crate) trait Detached {}

impl Detached for () {}
impl Detached for bool {}
impl Detached for u16 {}
impl Detached for i16 {}
impl Detached for crate::shape::Run {}
impl<T: Detached> Detached for Option<T> {}
impl<A: Detached, B: Detached> Detached for (A, B) {}
impl<A: Detached, B: Detached, C: Detached> Detached for (A, B, C) {}

/// The font model and its instances, taken whole when the font retires.
struct Kept {
    font: model::Font,
    /// Whether the font has a usable `wght` axis, read on the first weighted call.
    varies: Option<bool>,
    instances: Instances,
}

/// A font's model, or nothing once the font is retired. No `Debug`: a font prints nothing.
pub(super) struct Model {
    /// The lock is held only to clone a model out, to keep an instance or to take it all: no
    /// call into a model and no drop of one runs under the lock.
    slot: Mutex<Option<Kept>>,
    /// Set once a call panicked, before the model is taken: read without the lock, by every
    /// view of the font and every fallback lookup that meets it.
    retired: AtomicBool,
    /// The shape plans built for the model and its instances, behind a lock of their own (never
    /// held with `slot`'s); dropped when the font retires.
    plans: ShapePlans,
}

impl Model {
    /// The model of face `index` of `bytes`, once it is built and has shaped [`PROBE_TEXT`]
    /// without a panic; `None` when read-fonts finds no such face or either step panics. The
    /// bytes have passed the pre-pass. A shaping error is not a refusal: the shaper's answer
    /// for that font is an empty run, as it is for a face the shaper cannot use.
    pub(super) fn load(bytes: &FontData, index: u32) -> Option<Model> {
        let owner: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(Checked(bytes.clone()));
        let built = catching(|| model::Font::new(owner, index))??;
        #[cfg(test)]
        count_parse();
        let model = Model {
            slot: Mutex::new(Some(Kept {
                font: built,
                varies: None,
                instances: Instances::default(),
            })),
            retired: AtomicBool::new(false),
            plans: ShapePlans::default(),
        };
        model.call(shape_probe_text)?;
        Some(model)
    }

    /// `f` on the model at its default location, in `catch_unwind`. `None` when the font is
    /// retired, and when `f` panics, which retires it.
    pub(super) fn call<R: Detached>(&self, f: impl FnOnce(&model::Font) -> R) -> Option<R> {
        let model = self.lock().as_ref()?.font.clone();
        let answer = catching(|| f(&model));
        if answer.is_none() {
            drop(model);
            self.retire();
        }
        answer
    }

    /// `f` on the model at `weight` (held to [`crate::weight::MIN`]..=[`crate::weight::MAX`]),
    /// in one `catch_unwind` with the building of that weight's instance: the instance kept
    /// for the weight, else one built now and kept, when `varies` (asked once per font, of the
    /// model) says the face has a usable `wght` axis; the model as it is otherwise. `None` when
    /// the font is retired, and when anything in the call panics, which retires it.
    pub(super) fn call_at<R: Detached>(
        &self,
        weight: u16,
        varies: impl FnOnce(&model::Font) -> bool,
        f: impl FnOnce(&model::Font) -> R,
    ) -> Option<R> {
        let weight = crate::weight::clamp(weight);
        let (base, varied, kept) = {
            let slot = self.lock();
            let kept = slot.as_ref()?;
            let instance = kept.instances.get(weight).cloned();
            (kept.font.clone(), kept.varies, instance)
        };
        let answer = catching(|| {
            let varies = varied.unwrap_or_else(|| varies(&base));
            match &kept {
                Some(instance) => (f(instance), varies, None),
                None if varies => {
                    #[cfg(test)]
                    INSTANCE_BUILDS.with(|b| b.set(b.get() + 1));
                    let instance = crate::weight::instance(&base, weight);
                    (f(&instance), varies, Some(instance))
                }
                None => (f(&base), varies, None),
            }
        });
        drop((base, kept));
        let Some((answer, varies, built)) = answer else {
            self.retire();
            return None;
        };
        self.keep(weight, varies, built);
        Some(answer)
    }

    /// Notes whether the font varies, and keeps `built` as the instance at `weight`; what that
    /// replaces is dropped after the lock. A font retired meanwhile keeps nothing.
    fn keep(&self, weight: u16, varies: bool, built: Option<model::Font>) {
        let replaced = {
            let mut slot = self.lock();
            match slot.as_mut() {
                Some(kept) => {
                    kept.varies = Some(varies);
                    built.and_then(|font| kept.instances.keep(weight, font))
                }
                None => built,
            }
        };
        drop(replaced);
    }

    /// Replaces the model with one parsed again from `bytes`, and drops the weight instances:
    /// the caches harfrust and read-fonts keep inside the old model (code points and glyphs
    /// of recently shaped text, in slots with no call that clears them) go with it, and the
    /// next call builds them again. A retired model stays retired. A parse that fails or
    /// panics retires the font, as any call into the model does (the bytes passed the load
    /// probe and cannot change, so this does not happen to a font that loaded).
    pub(super) fn renew(&self, bytes: &FontData, index: u32) {
        if self.is_retired() {
            return;
        }
        let owner: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(Checked(bytes.clone()));
        let Some(Some(built)) = catching(|| model::Font::new(owner, index)) else {
            self.retire();
            return;
        };
        #[cfg(test)]
        RENEWALS.with(|n| n.set(n.get() + 1));
        let old = {
            let mut slot = self.lock();
            slot.as_mut().map(|kept| {
                std::mem::replace(
                    kept,
                    Kept {
                        font: built,
                        varies: None,
                        instances: Instances::default(),
                    },
                )
            })
        };
        drop(old);
    }

    /// Whether a call panicked: the model is gone.
    pub(super) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }

    /// How many weight instances the font keeps.
    #[cfg(test)]
    pub(super) fn kept_instances(&self) -> usize {
        self.lock().as_ref().map_or(0, |kept| kept.instances.len())
    }

    /// The font's shape plans.
    pub(super) fn plans(&self) -> &ShapePlans {
        &self.plans
    }

    fn retire(&self) {
        self.retired.store(true, Ordering::Release);
        let kept = self.lock().take();
        drop(kept);
        self.plans.clear();
    }

    /// The slot's lock. A poisoned lock is recovered: no code that can panic runs under it (a
    /// clone of a model is a reference count, keeping an instance a push onto a short list).
    fn lock(&self) -> MutexGuard<'_, Option<Kept>> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shapes [`PROBE_TEXT`] once, so the shaper builds its layout caches for the font now.
fn shape_probe_text(model: &model::Font) {
    let font = harfrust::ShaperFont::new(model);
    let mut buffer = harfrust::Buffer::new();
    buffer.push_str(PROBE_TEXT);
    buffer.guess_segment_properties();
    // See `Model::load`: an error is no refusal.
    let _ = harfrust::shape(&font, &mut buffer, harfrust::ShapeOptions::new());
}

/// `f` in `catch_unwind`; `None` when it panics, its payload dropped by
/// [`drop_panic_payload`].
fn catching<R>(f: impl FnOnce() -> R) -> Option<R> {
    match catch_unwind(AssertUnwindSafe(|| {
        #[cfg(test)]
        fire_seam();
        f()
    })) {
        Ok(answer) => Some(answer),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many model calls on this thread pass before one panics (see [`panic_on_call`]);
    /// `None` when none is to panic.
    static PANIC_AFTER: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// How many times this thread parsed a font: a model built, or a view of the old crates.
    static PARSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many weight instances this thread built.
    static INSTANCE_BUILDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The weight instances built on this thread.
#[cfg(test)]
pub(crate) fn instance_builds() -> u64 {
    INSTANCE_BUILDS.with(std::cell::Cell::get)
}

/// The panic of the test seam.
#[cfg(test)]
const SEAM_PANIC: &str = "the test seam made this model call panic";

/// Makes one model call on this thread panic, once: the one after `skip` more calls pass. A
/// model call is a model build, the probe's shaping, a [`Model::call`] or a [`Model::call_at`],
/// so opening a font makes two (`panic_on_call(0)` panics its build, `panic_on_call(1)` its
/// probe's shaping), and shaping a run or reading line metrics one.
#[cfg(test)]
pub(crate) fn panic_on_call(skip: u32) {
    PANIC_AFTER.with(|p| p.set(Some(skip)));
}

#[cfg(test)]
fn fire_seam() {
    match PANIC_AFTER.with(std::cell::Cell::get) {
        Some(0) => {
            PANIC_AFTER.with(|p| p.set(None));
            panic!("{SEAM_PANIC}");
        }
        Some(n) => PANIC_AFTER.with(|p| p.set(Some(n - 1))),
        None => {}
    }
}

#[cfg(test)]
thread_local! {
    /// How many models this thread replaced.
    static RENEWALS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many models this thread replaced ([`Model::renew`]).
#[cfg(test)]
pub(crate) fn renewals() -> u64 {
    RENEWALS.with(std::cell::Cell::get)
}

/// Counts one parse of a font's bytes on this thread.
#[cfg(test)]
pub(super) fn count_parse() {
    PARSES.with(|p| p.set(p.get() + 1));
}

/// The parses counted on this thread.
#[cfg(test)]
pub(crate) fn parses() -> u64 {
    PARSES.with(std::cell::Cell::get)
}
