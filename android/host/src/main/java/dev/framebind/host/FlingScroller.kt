package dev.framebind.host

import android.content.Context
import android.widget.OverScroller

/**
 * One fling run by a scroller, along one axis, always forwards from 0: the direction and the
 * fractional start offset stay in Rust. An interface so that [PlatformFlings] is
 * testable with JUnit alone; [OverScrollerFlingScroller] is the platform's. UI thread only.
 */
interface FlingScroller {
    /** Starts a fling from 0 at [speedPx] px/s (above 0), along X when [horizontal], else Y. */
    fun fling(speedPx: Int, horizontal: Boolean)

    /**
     * Moves the fling to the animation clock's time (`computeScrollOffset`). False once the
     * fling has ended; the call on which the time runs out still returns true, with
     * [position] at [finalPosition].
     */
    fun step(): Boolean

    /** The distance travelled along the flung axis, in whole px, as of the last [step]. */
    val position: Int

    /** Where the fling ends along the flung axis, in whole px. */
    val finalPosition: Int

    /** The current speed in px/s, never negative (`getCurrVelocity`). */
    val speed: Float

    /** Ends the fling where it is (`forceFinished(true)`). */
    fun stop()
}

/**
 * The platform's scroller (`android.widget.OverScroller`), flung as the probe of 2026-11-16
 * was. The two axes are different curves on some phones (probe P3: a maker tunes vertical
 * flings only), so a horizontal fling runs along X.
 */
class OverScrollerFlingScroller(context: Context) : FlingScroller {
    private val scroller = OverScroller(context)
    private var horizontal = false

    override fun fling(speedPx: Int, horizontal: Boolean) {
        this.horizontal = horizontal
        if (horizontal) {
            scroller.fling(0, 0, speedPx, 0, 0, Int.MAX_VALUE, 0, 0)
        } else {
            scroller.fling(0, 0, 0, speedPx, 0, 0, 0, Int.MAX_VALUE)
        }
    }

    override fun step(): Boolean = scroller.computeScrollOffset()

    override val position: Int
        get() = if (horizontal) scroller.currX else scroller.currY

    override val finalPosition: Int
        get() = if (horizontal) scroller.finalX else scroller.finalY

    override val speed: Float
        get() = scroller.currVelocity

    override fun stop() {
        scroller.forceFinished(true)
    }
}
