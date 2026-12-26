package dev.framebind.composetwin

/** Where the island dialog is in its life. */
enum class IslandPhase {
    /** Not shown. */
    GONE,

    /** The spring moves to 1 and the content fades in. */
    ENTERING,

    /** The shape has reached the card and the content is in: the card draws itself. */
    SETTLED,

    /** The content fades out while the shape is held at the card. */
    CLOSING_FADE,

    /** The spring moves the shape back to the pill. */
    SHRINKING,
}

/**
 * The island dialog's sequencing as plain values (the design's section 6.2 and 7.3): which phase
 * it is in, where the spring and the content are headed, and whether the actions take clicks.
 * No clock and no coroutine: the driver sends the events that its animations raise. The close's
 * fade holds the spring's target at 1 and does not wait for the spring to settle: the target
 * turns to 0 when the fade ends. The actions stay enabled through the fade and take no click
 * while the dialog leaves; the latch clears after the fade.
 */
class IslandSequence {
    var phase = IslandPhase.GONE
        private set

    /** The spring's target: 1 while the dialog enters or holds, 0 once it shrinks. */
    var springTarget = 0f
        private set

    /** The content's target level: 1 while it fades in or stays, 0 while it fades out. */
    var contentTarget = 0f
        private set

    /** Whether the actions are enabled: from the content's first showing to the end of the fade. */
    var actionsEnabled = false
        private set

    private var springSettled = false
    private var contentIn = false

    val visible: Boolean get() = phase != IslandPhase.GONE

    /** Whether the card draws its own background and shadow (at rest). */
    val settled: Boolean get() = phase == IslandPhase.SETTLED

    private val leaving: Boolean
        get() = phase == IslandPhase.CLOSING_FADE || phase == IslandPhase.SHRINKING

    /** Whether the actions run when clicked: enabled, and the dialog is not leaving. */
    val actionsAcceptClicks: Boolean get() = actionsEnabled && !leaving

    /** Whether touches on the card are taken: before the latch and while the dialog leaves. */
    val shieldUp: Boolean get() = !actionsEnabled || leaving

    /** Opens, or turns a leaving dialog round from where it is. */
    fun open() {
        when (phase) {
            IslandPhase.GONE, IslandPhase.SHRINKING -> {
                actionsEnabled = false
                contentTarget = 0f
            }
            IslandPhase.CLOSING_FADE -> contentTarget = 1f
            IslandPhase.ENTERING, IslandPhase.SETTLED -> return
        }
        phase = IslandPhase.ENTERING
        springTarget = 1f
        springSettled = false
        contentIn = false
    }

    /** Closes; at a [contentLevel] of 0 (the content never showed) the fade is skipped. */
    fun close(contentLevel: Float) {
        when (phase) {
            IslandPhase.GONE, IslandPhase.CLOSING_FADE, IslandPhase.SHRINKING -> return
            IslandPhase.ENTERING, IslandPhase.SETTLED -> Unit
        }
        if (contentLevel > 0f) {
            phase = IslandPhase.CLOSING_FADE
            contentTarget = 0f
        } else {
            startShrinking()
        }
    }

    /** The gap rule holds: the content starts to fade in and the actions are enabled. */
    fun onContentShowing() {
        if (phase != IslandPhase.ENTERING) return
        actionsEnabled = true
        contentTarget = 1f
    }

    fun onContentFullyIn() {
        if (phase != IslandPhase.ENTERING) return
        contentIn = true
        settleIfDone()
    }

    fun onSpringSettled() {
        if (phase != IslandPhase.ENTERING) return
        springSettled = true
        settleIfDone()
    }

    /** The fade-out ended: the spring's target turns to 0 and the latch clears. */
    fun onContentFadedOut() {
        if (phase != IslandPhase.CLOSING_FADE) return
        startShrinking()
    }

    /** The shape reached the pill: the exit is over. */
    fun onShapeAtPill() {
        if (phase != IslandPhase.SHRINKING) return
        phase = IslandPhase.GONE
    }

    private fun settleIfDone() {
        if (springSettled && contentIn) phase = IslandPhase.SETTLED
    }

    private fun startShrinking() {
        phase = IslandPhase.SHRINKING
        springTarget = 0f
        actionsEnabled = false
    }
}
