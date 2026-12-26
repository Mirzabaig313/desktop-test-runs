package dev.framebind.nativetwin

import android.animation.TimeInterpolator
import android.view.animation.DecelerateInterpolator
import android.view.animation.LinearInterpolator
import android.view.animation.PathInterpolator

/**
 * The four easings of framebind-core as `TimeInterpolator`s for `ValueAnimator`. The platform's
 * own where it has the same curve; hand-written ([Curves]) where it has not.
 */
enum class Easing {
    LINEAR,

    /** 1 − (1 − t)³: the platform's `DecelerateInterpolator(1.5f)` computes exactly this. */
    EASE_OUT,

    /** Cubic ease in-out: hand-written. `AccelerateDecelerateInterpolator` is a cosine curve. */
    EASE_IN_OUT,

    /** Material's standard curve, cubic-bezier(0.2, 0, 0, 1): the platform's `PathInterpolator`. */
    STANDARD;

    fun interpolator(): TimeInterpolator = when (this) {
        LINEAR -> LinearInterpolator()
        EASE_OUT -> DecelerateInterpolator(1.5f)
        EASE_IN_OUT -> TimeInterpolator { Curves.easeInOut(it) }
        STANDARD -> PathInterpolator(0.2f, 0f, 0f, 1f)
    }
}
