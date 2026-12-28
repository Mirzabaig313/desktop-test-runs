package dev.framebind.lab.energy

import android.app.UiAutomation
import android.graphics.PointF
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent

/**
 * Touch input injected by the test, since on Test Lab `input swipe` from the shell does not work.
 */
internal class ProbeInput(
    private val automationSource: () -> UiAutomation,
    private val widthPx: Int,
    private val heightPx: Int,
) {
    class Counts(val accepted: Int, val total: Int)

    fun tap(x: Float, y: Float): Counts {
        val downTime = SystemClock.uptimeMillis()
        var accepted = if (send(downTime, MotionEvent.ACTION_DOWN, x, y)) 1 else 0
        Thread.sleep(TAP_HOLD_MS)
        if (send(downTime, MotionEvent.ACTION_UP, x, y)) accepted++
        return Counts(accepted, 2)
    }

    fun tap(point: PointF): Counts = tap(point.x, point.y)

    fun back(): Counts {
        val downTime = SystemClock.uptimeMillis()
        var accepted = if (sendKey(downTime, KeyEvent.ACTION_DOWN)) 1 else 0
        Thread.sleep(TAP_HOLD_MS)
        if (sendKey(downTime, KeyEvent.ACTION_UP)) accepted++
        return Counts(accepted, 2)
    }

    private fun sendKey(downTime: Long, action: Int): Boolean {
        val event = KeyEvent(downTime, SystemClock.uptimeMillis(), action, KeyEvent.KEYCODE_BACK, 0)
        event.source = InputDevice.SOURCE_KEYBOARD
        return automationSource().injectInputEvent(event, true)
    }

    /** Half the height in about 100 ms. Returns once the system has handled it. */
    fun flingUp(): Counts = fling(LIST_FROM, LIST_TO, LIST_FLING_MS)

    fun fling(startFraction: Float, endFraction: Float, durationMs: Long): Counts {
        val downTime = SystemClock.uptimeMillis()
        val moves = sweep(downTime, startFraction, endFraction, durationMs)
        val x = widthPx / 2f
        var accepted = moves.accepted
        if (send(downTime, MotionEvent.ACTION_UP, x, heightPx * endFraction)) accepted++
        return Counts(accepted, moves.total + 1)
    }

    /** A swipe that rests before lifting, so the page does not coast. */
    fun drag(
        startFraction: Float,
        endFraction: Float,
        durationMs: Long,
        holdMs: Long = DRAG_HOLD_MS,
    ): Counts {
        val downTime = SystemClock.uptimeMillis()
        val moves = sweep(downTime, startFraction, endFraction, durationMs)
        val x = widthPx / 2f
        val endY = heightPx * endFraction
        Thread.sleep(holdMs)
        var accepted = moves.accepted
        if (send(downTime, MotionEvent.ACTION_MOVE, x, endY)) accepted++
        if (send(downTime, MotionEvent.ACTION_UP, x, endY)) accepted++
        return Counts(accepted, moves.total + 2)
    }

    private fun sweep(
        downTime: Long,
        startFraction: Float,
        endFraction: Float,
        durationMs: Long,
    ): Counts {
        val x = widthPx / 2f
        val startY = heightPx * startFraction
        val endY = heightPx * endFraction
        val steps = maxOf(MIN_MOVE_STEPS, (durationMs / MOVE_INTERVAL_MS).toInt())
        val interval = durationMs / steps
        var accepted = if (send(downTime, MotionEvent.ACTION_DOWN, x, startY)) 1 else 0
        for (step in 1..steps) {
            Thread.sleep(interval)
            val y = startY + (endY - startY) * step / steps
            if (send(downTime, MotionEvent.ACTION_MOVE, x, y)) accepted++
        }
        return Counts(accepted, steps + 1)
    }

    private fun send(downTime: Long, action: Int, x: Float, y: Float): Boolean {
        val event = MotionEvent.obtain(downTime, SystemClock.uptimeMillis(), action, x, y, 0)
        event.source = InputDevice.SOURCE_TOUCHSCREEN
        try {
            return automationSource().injectInputEvent(event, true)
        } finally {
            event.recycle()
        }
    }

    private companion object {
        const val MIN_MOVE_STEPS = 8
        const val MOVE_INTERVAL_MS = 12L

        const val LIST_FROM = 0.75f
        const val LIST_TO = 0.25f
        const val LIST_FLING_MS = 100L
        const val TAP_HOLD_MS = 50L

        // Longer than the velocity tracker looks back.
        const val DRAG_HOLD_MS = 150L
    }
}
