//! How tinted a look draws its glass.

use crate::reactive::effect;
use crate::view::Env;

const STEPS: f32 = 255.0;

/// How tinted a look draws its glass, in 256 steps from clear to tinted. The app chooses it with
/// [`Env::glass_level_override`](crate::Env::glass_level_override), and a look reads it from
/// [`Env::glass_level`](crate::Env::glass_level). The core only stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlassLevel {
    /// 0 is clear, 255 is tinted.
    step: u8,
}

impl Default for GlassLevel {
    fn default() -> GlassLevel {
        GlassLevel::DEFAULT
    }
}

impl GlassLevel {
    /// The clearest glass.
    pub const CLEAR: GlassLevel = GlassLevel { step: 0 };
    /// The level at start, in the middle.
    pub const DEFAULT: GlassLevel = GlassLevel { step: 128 };
    /// The most tinted glass.
    pub const TINTED: GlassLevel = GlassLevel { step: 255 };

    /// The level nearest to `fraction`, from 0 (clear) to 1 (tinted). Values outside are clamped,
    /// and NaN gives [`GlassLevel::DEFAULT`].
    pub fn from_fraction(fraction: f32) -> GlassLevel {
        if fraction.is_nan() {
            return GlassLevel::DEFAULT;
        }
        let scaled = (fraction.clamp(0.0, 1.0) * STEPS).round();
        GlassLevel { step: scaled as u8 }
    }

    /// The level from 0 (clear) to 1 (tinted). [`GlassLevel::from_fraction`] turns it back into the
    /// same level.
    pub fn fraction(self) -> f32 {
        f32::from(self.step) / STEPS
    }
}

/// Keeps [`Env::glass_level`] in step with the override. The effect reads the level too, so a
/// direct write to it is undone at the next flush.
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
