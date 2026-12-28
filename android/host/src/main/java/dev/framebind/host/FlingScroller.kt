package dev.framebind.host

import android.content.Context
import android.widget.OverScroller

/**
 * One fling along one axis, always forwards from 0. Rust keeps the direction and the start offset.
 * UI thread only.
 */
interface FlingScroller {
    /** Starts from 0 at [speedPx] px/s, above 0, along X when [horizontal] and else along Y. */
    fun fling(speedPx: Int, horizontal: Boolean)

    /**
     * Moves the fling to the animation clock's time. False once it has ended. The call on which it
     * ends still returns true, with [position] at [finalPosition].
     */
    fun step(): Boolean

    /** The distance travelled in whole px, as of the last [step]. */
    val position: Int

    /** Where the fling ends, in whole px. */
    val finalPosition: Int

    /** In px/s, never negative. */
    val speed: Float

    /** Ends the fling where it is. */
    fun stop()
}

/**
 * Runs `android.widget.OverScroller`. A horizontal fling runs along X because some phone makers
 * change the vertical curve only.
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
