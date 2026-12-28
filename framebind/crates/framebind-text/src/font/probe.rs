//! The font model a [`super::Font`] keeps, and the only way to call into it.
//!
//! read-fonts fills caches inside the model on first use, so a hostile table can make any call
//! panic, not only the build. Every call runs in `catch_unwind`, and a panic retires the font: its
//! model is dropped and every later call returns `None`.
//!
//! `AssertUnwindSafe` is sound because the model is never read again after a panic. Buffers that a
//! call writes to (the shaper's and the outline lists) are cleared before their next use. With
//! `panic = "abort"` a hostile font would end the process, so no profile sets it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use read_fonts::model;

use super::FontData;
use crate::shape::plans::ShapePlans;
use crate::unwind::drop_panic_payload;
use crate::weight::Instances;

/// Latin letters with a common ligature, a space and a digit, so the shaper reads `cmap`, `GSUB`
/// and `GPOS`.
const PROBE_TEXT: &str = "Afi 1";

/// Goes through [`FontData::as_bytes`] on each table read, so an owner whose bytes moved panics
/// inside the call, before a parser sees them. Slices that read-fonts keeps from an earlier read
/// are not checked again.
struct Checked(FontData);

impl AsRef<[u8]> for Checked {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// A value that holds nothing of the font's model, so that retiring a font drops every handle on
/// it. The bound covers the answer only: a closure must not store a clone of the model in what it
/// captures either.
pub(crate) trait Detached {}

impl Detached for () {}
impl Detached for bool {}
impl Detached for u16 {}
impl Detached for i16 {}
impl Detached for crate::shape::Run {}
impl<T: Detached> Detached for Option<T> {}
impl<A: Detached, B: Detached> Detached for (A, B) {}
impl<A: Detached, B: Detached, C: Detached> Detached for (A, B, C) {}

struct Kept {
    font: model::Font,
    /// Whether the font has a usable `wght` axis. Read on the first weighted call.
    varies: Option<bool>,
    instances: Instances,
}

pub(super) struct Model {
    /// Held only to clone, keep or take a model. No call into a model and no drop of one runs under
    /// the lock.
    slot: Mutex<Option<Kept>>,
    /// Set before the model is taken, and read without the lock.
    retired: AtomicBool,
    /// Behind a lock of their own, never held together with `slot`'s.
    plans: ShapePlans,
}

impl Model {
    /// Builds the model of face `index` and shapes [`PROBE_TEXT`]. `None` when there is no such
    /// face or either step panics. A shaping error is no refusal: such a font shapes to empty runs.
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

    /// Runs `f` on the model at its default location. `None` when the font is retired, or when `f`
    /// panics, which retires it.
    pub(super) fn call<R: Detached>(&self, f: impl FnOnce(&model::Font) -> R) -> Option<R> {
        let model = self.lock().as_ref()?.font.clone();
        let answer = catching(|| f(&model));
        if answer.is_none() {
            drop(model);
            self.retire();
        }
        answer
    }

    /// [`Self::call`] on the instance at `weight`, built and kept when it is new. `varies` is asked
    /// once per font whether the face has a usable `wght` axis. Without one, `f` gets the model
    /// itself.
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

    /// Keeps nothing when the font was retired meanwhile.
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

    /// Replaces the model with a new one from `bytes` and drops the weight instances. harfrust and
    /// read-fonts cache code points and glyphs of recent text in the model and have no call that
    /// clears them.
    ///
    /// A retired model stays retired, and a failed parse retires the font.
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

    pub(super) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn kept_instances(&self) -> usize {
        self.lock().as_ref().map_or(0, |kept| kept.instances.len())
    }

    pub(super) fn plans(&self) -> &ShapePlans {
        &self.plans
    }

    fn retire(&self) {
        self.retired.store(true, Ordering::Release);
        let kept = self.lock().take();
        drop(kept);
        self.plans.clear();
    }

    /// Recovers a poisoned lock: no code that can panic runs under it.
    fn lock(&self) -> MutexGuard<'_, Option<Kept>> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn shape_probe_text(model: &model::Font) {
    let font = harfrust::ShaperFont::new(model);
    let mut buffer = harfrust::Buffer::new();
    buffer.push_str(PROBE_TEXT);
    buffer.guess_segment_properties();
    // See [`Model::load`].
    let _ = harfrust::shape(&font, &mut buffer, harfrust::ShapeOptions::new());
}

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
    /// Model calls that pass before one panics.
    static PANIC_AFTER: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static PARSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static INSTANCE_BUILDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn instance_builds() -> u64 {
    INSTANCE_BUILDS.with(std::cell::Cell::get)
}

#[cfg(test)]
const SEAM_PANIC: &str = "the test seam made this model call panic";

/// Makes one model call on this thread panic, after `skip` more calls pass. Opening a font makes
/// two calls: the build and the probe's shaping.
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
    static RENEWALS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn renewals() -> u64 {
    RENEWALS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn count_parse() {
    PARSES.with(|p| p.set(p.get() + 1));
}

#[cfg(test)]
pub(crate) fn parses() -> u64 {
    PARSES.with(std::cell::Cell::get)
}
