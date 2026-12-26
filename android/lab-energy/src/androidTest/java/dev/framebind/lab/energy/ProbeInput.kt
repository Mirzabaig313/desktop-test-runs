package dev.framebind.lab.energy

import android.app.UiAutomation
import android.graphics.PointF
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent

/**
 * Touch input from the test itself, through [UiAutomation.injectInputEvent]. The shell's
 * `input swipe` is out on Test Lab: a process started from the shell cannot take binder
 * callbacks.
 */
internal class ProbeInput(
    private val automationSource: () -> UiAutomation,
    private val widthPx: Int,
    private val heightPx: Int,
) {
    /** How many events [flingUp] or [tap] sent and how many the system accepted. */
    class Counts(val accepted: Int, val total: Int)

    /** A tap at ([x], [y]) in screen pixels: a down and an up 50 ms later. */
    fun tap(x: Float, y: Float): Counts {
        val downTime = SystemClock.uptimeMillis()
        var accepted = if (send(downTime, MotionEvent.ACTION_DOWN, x, y)) 1 else 0
        Thread.sleep(TAP_HOLD_MS)
        if (send(downTime, MotionEvent.ACTION_UP, x, y)) accepted++
        return Counts(accepted, 2)
    }

    /** A tap at [point] (screen pixels). */
    fun tap(point: PointF): Counts = tap(point.x, point.y)

    /** The Back key: a down and an up 50 ms later, as `input keyevent KEYCODE_BACK` sends it. */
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

    /**
     * One upward fling of the screen centre, as `scripts/measure.sh` sends it: half the screen
     * height in about 100 ms. Runs on the instrumentation thread; each event is injected with
     * `sync = true`, so the call returns once the system has handled it.
     */
    fun flingUp(): Counts = fling(LIST_FROM, LIST_TO, LIST_FLING_MS)

    /**
     * A vertical swipe at the screen's centre from [startFraction] to [endFraction] of the height
     * over about [durationMs], in moves about 12 ms apart. Same threading as [flingUp].
     */
    fun fling(startFraction: Float, endFraction: Float, durationMs: Long): Counts {
        val downTime = SystemClock.uptimeMillis()
        val moves = sweep(downTime, startFraction, endFraction, durationMs)
        val x = widthPx / 2f
        var accepted = moves.accepted
        if (send(downTime, MotionEvent.ACTION_UP, x, heightPx * endFraction)) accepted++
        return Counts(accepted, moves.total + 1)
    }

    /**
     * A vertical swipe like [fling] that stops before it lifts: after the last move the finger
     * rests [holdMs] and one more move at the same place is sent, so the lift carries no speed and
     * the page does not coast on after the finger. Same threading as [flingUp].
     */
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

    /** The down and the moves of a vertical swipe at the screen's centre, without the lift. */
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

        // The List fling of scripts/compare.sh: 75% to 25% of the height in 100 ms.
        const val LIST_FROM = 0.75f
        const val LIST_TO = 0.25f
        const val LIST_FLING_MS = 100L
        const val TAP_HOLD_MS = 50L

        // Longer than the velocity tracker's look-back (100 ms), so a drag lifts at no speed.
        const val DRAG_HOLD_MS = 150L
    }
}
