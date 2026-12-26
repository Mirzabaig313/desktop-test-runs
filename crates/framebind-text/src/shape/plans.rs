//! A font's shape plans, kept from run to run.
//!
//! harfrust compiles a plan (the lookups and features a script and direction select in the
//! font's `GSUB` and `GPOS`) for every call that is given none, and layout splits a paragraph
//! into a run per script, so a Japanese line of a dozen Han and kana runs would compile a dozen
//! plans. A font keeps its plans instead, as HarfBuzz caches them: found by harfrust's own
//! `ShapePlanKey` (script, direction, language, features, and the font's feature variations and
//! location where its lookups vary), so a plan is reused only where harfrust would build the
//! same one.
//!
//! A plan holds the font's lookup lists and masks for a script, never text, glyph ids of a text
//! or positions. Which scripts a font keeps plans for tells what kinds of text it shaped, so
//! [`crate::TextPainter::clear_text_caches`] drops the plans of every font of the painter's
//! collection with the shaped paragraphs; a font held outside a collection keeps its own until
//! it drops or retires.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use harfrust::{Direction, Script, ShapePlan, ShapePlanKey};
use read_fonts::model;

/// The most shape plans a font keeps ([`ShapePlans`]). A paragraph of Japanese with Latin words
/// uses five: Latin, Han, Hiragana and Katakana, and none for text with no script of its own
/// (digits and emoji alone); the three left cover another script or two in the same note
/// (Cyrillic, Greek) or a second weight of a font whose lookups vary with it. A new plan past
/// the bound replaces the one used longest ago, which is built again when its script comes
/// back.
pub(crate) const MAX_SHAPE_PLANS: usize = 8;

/// The shape plans one font keeps, the one used longest ago first, at most
/// [`MAX_SHAPE_PLANS`].
///
/// Two threads that shape with one font at once may both build a plan for the same script;
/// the second to keep its plan finds the first's under the lock and uses that one, dropping
/// its own, so a plan is kept once.
///
/// No `Debug`: a font prints nothing.
#[derive(Default)]
pub(crate) struct ShapePlans {
    /// The lock is held only to look a plan up, to keep one or to take them all: no plan is
    /// built and none is dropped under it.
    kept: Mutex<Vec<Arc<ShapePlan>>>,
}

impl ShapePlans {
    /// The plan for `model` (the font at the weight it shapes at) with `script` and
    /// `direction`, no language and no features: the kept one, which becomes the one used
    /// last, else one built now and kept, which replaces the one used longest ago when
    /// [`MAX_SHAPE_PLANS`] are kept. Called inside the font's panic boundary, as building a
    /// plan reads the font's tables.
    pub(crate) fn get(
        &self,
        model: &model::Font,
        script: Option<Script>,
        direction: Direction,
    ) -> Arc<ShapePlan> {
        let key = ShapePlanKey::new(model, script, direction);
        if let Some(plan) = Self::take_kept(&mut self.lock(), &key) {
            return plan;
        }
        #[cfg(test)]
        super::count_plan_build();
        let built = Arc::new(ShapePlan::new(model, direction, script, None, &[]));
        let (plan, dropped) = {
            let mut kept = self.lock();
            match Self::take_kept(&mut kept, &key) {
                // Another thread kept the same plan meanwhile: that one is used.
                Some(plan) => (plan, Some(built)),
                None => {
                    let oldest = (kept.len() >= MAX_SHAPE_PLANS).then(|| kept.remove(0));
                    kept.push(Arc::clone(&built));
                    (built, oldest)
                }
            }
        };
        drop(dropped);
        plan
    }

    /// The kept plan that `key` matches, moved to the back as the one used last.
    fn take_kept(kept: &mut Vec<Arc<ShapePlan>>, key: &ShapePlanKey<'_>) -> Option<Arc<ShapePlan>> {
        let at = kept.iter().position(|plan| key.matches(plan))?;
        let plan = kept.remove(at);
        kept.push(Arc::clone(&plan));
        Some(plan)
    }

    /// Drops every kept plan (outside the lock).
    pub(crate) fn clear(&self) {
        let kept = std::mem::take(&mut *self.lock());
        drop(kept);
    }

    /// How many plans are kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }

    /// The lock. A poisoned lock is recovered: no code that can panic runs under it (a lookup
    /// by key, a push and a removal on a short list).
    fn lock(&self) -> MutexGuard<'_, Vec<Arc<ShapePlan>>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
