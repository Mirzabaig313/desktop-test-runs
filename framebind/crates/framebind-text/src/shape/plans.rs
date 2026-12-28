//! A font's shape plans, kept from run to run.
//!
//! harfrust compiles a plan for every call that is given none, and layout splits a paragraph into a
//! run per script, so a Japanese line would compile a dozen plans. A kept plan is reused only when
//! harfrust's `ShapePlanKey` matches.
//!
//! A plan holds no text, but the scripts a font has plans for tell what kinds of text it shaped.
//! [`crate::TextPainter::clear_text_caches`] drops them.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use harfrust::{Direction, Script, ShapePlan, ShapePlanKey};
use read_fonts::model;

/// Most plans of a font. Japanese with Latin words uses five. A new plan past the bound replaces
/// the one used longest ago.
pub(crate) const MAX_SHAPE_PLANS: usize = 8;

/// The shape plans of one font, the one used longest ago first. No `Debug`, because a font prints
/// nothing.
#[derive(Default)]
pub(crate) struct ShapePlans {
    /// No plan is built or dropped under the lock.
    kept: Mutex<Vec<Arc<ShapePlan>>>,
}

impl ShapePlans {
    /// The kept plan for `script` and `direction`, or a new one. Call it inside the font's panic
    /// boundary, because building a plan reads the font's tables.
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
                // Another thread kept the same plan meanwhile.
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

    /// Moves the plan to the back, as the one used last.
    fn take_kept(kept: &mut Vec<Arc<ShapePlan>>, key: &ShapePlanKey<'_>) -> Option<Arc<ShapePlan>> {
        let at = kept.iter().position(|plan| key.matches(plan))?;
        let plan = kept.remove(at);
        kept.push(Arc::clone(&plan));
        Some(plan)
    }

    pub(crate) fn clear(&self) {
        let kept = std::mem::take(&mut *self.lock());
        drop(kept);
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }

    /// Recovers a poisoned lock: no code that can panic runs under it.
    fn lock(&self) -> MutexGuard<'_, Vec<Arc<ShapePlan>>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
