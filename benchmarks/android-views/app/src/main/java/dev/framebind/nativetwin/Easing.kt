package dev.framebind.nativetwin

import android.animation.TimeInterpolator
import android.view.animation.DecelerateInterpolator
import android.view.animation.LinearInterpolator
import android.view.animation.PathInterpolator

enum class Easing {
    LINEAR,

    EASE_OUT,

    EASE_IN_OUT,

    STANDARD;

    fun interpolator(): TimeInterpolator = when (this) {
        LINEAR -> LinearInterpolator()
        EASE_OUT -> DecelerateInterpolator(1.5f)
        EASE_IN_OUT -> TimeInterpolator { Curves.easeInOut(it) }
        STANDARD -> PathInterpolator(0.2f, 0f, 0f, 1f)
    }
}
