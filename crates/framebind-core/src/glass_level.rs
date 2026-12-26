//! How tinted a look draws its glass: one value from clear to tinted, which the app may choose.

use crate::reactive::effect;
use crate::view::Env;

/// The number of steps from clear to tinted, as the divisor of a fraction.
const STEPS: f32 = 255.0;

/// How tinted glass is drawn, from clear (see-through, little tint) to tinted (more frosted,
/// more tint), in 255 equal steps. Core keeps it in [`Env::glass_level`](crate::Env::glass_level),
/// for a look to read; core itself draws nothing by it. No host reads a system setting for it:
/// it is the app's choice ([`Env::glass_level_override`](crate::Env::glass_level_override)),
/// and [`GlassLevel::DEFAULT`] otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlassLevel {
    /// The step: 0 is clear, 255 is tinted.
    step: u8,
}

impl Default for GlassLevel {
    /// [`GlassLevel::DEFAULT`].
    fn default() -> GlassLevel {
        GlassLevel::DEFAULT
    }
}

impl GlassLevel {
    /// The clearest glass: fraction 0.
    pub const CLEAR: GlassLevel = GlassLevel { step: 0 };
    /// The level at start: step 128 of 255, the middle; `from_fraction(0.5)` gives it.
    pub const DEFAULT: GlassLevel = GlassLevel { step: 128 };
    /// The most tinted glass: fraction 1.
    pub const TINTED: GlassLevel = GlassLevel { step: 255 };

    /// The level nearest to `fraction`, where 0 is [`GlassLevel::CLEAR`] and 1 is
    /// [`GlassLevel::TINTED`] (a settings slider's value). A value under 0 is clear, one over
    /// 1 tinted, and NaN is [`GlassLevel::DEFAULT`].
    pub fn from_fraction(fraction: f32) -> GlassLevel {
        if fraction.is_nan() {
            return GlassLevel::DEFAULT;
        }
        let scaled = (fraction.clamp(0.0, 1.0) * STEPS).round();
        // In 0..=255 after the clamp, so the cast keeps the value.
        GlassLevel { step: scaled as u8 }
    }

    /// The level as a fraction from 0 (clear) to 1 (tinted). [`GlassLevel::from_fraction`] of
    /// it gives the same level back.
    pub fn fraction(self) -> f32 {
        f32::from(self.step) / STEPS
    }
}

/// Keeps [`Env::glass_level`] at `glass_level_override.unwrap_or(GlassLevel::DEFAULT)`. It
/// reads the level too, so a direct write of it is undone at the next flush. An equal value
/// writes nothing, so it asks for no frame and reruns nothing that reads the level.
pub(crate) fn follow_glass_level(env: Env) {
    effect(move || {
        let want = env
            .glass_level_override
            .get()
            .unwrap_or(GlassLevel::DEFAULT);
        if env.glass_level.get() != want {
            env.glass_level.set(want);
        }
    });
}
