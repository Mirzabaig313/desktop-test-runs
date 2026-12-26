package dev.framebind.nativetwin

import android.os.Build
import android.view.MotionEvent

/**
 * An event's time in ns on `Choreographer`'s clock: exact from API 34, the ms time × 1 000 000
 * before (as the gallery's host).
 */
fun eventNanos(event: MotionEvent): Long =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        event.eventTimeNanos
    } else {
        event.eventTime * 1_000_000L
    }
