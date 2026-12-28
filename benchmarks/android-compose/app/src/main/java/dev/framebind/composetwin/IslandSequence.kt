package dev.framebind.composetwin

enum class IslandPhase {
    GONE,

    ENTERING,

    SETTLED,

    CLOSING_FADE,

    SHRINKING,
}

class IslandSequence {
    var phase = IslandPhase.GONE
        private set

    var springTarget = 0f
        private set

    var contentTarget = 0f
        private set

    var actionsEnabled = false
        private set

    private var springSettled = false
    private var contentIn = false

    val visible: Boolean get() = phase != IslandPhase.GONE

    val settled: Boolean get() = phase == IslandPhase.SETTLED

    private val leaving: Boolean
        get() = phase == IslandPhase.CLOSING_FADE || phase == IslandPhase.SHRINKING

    val actionsAcceptClicks: Boolean get() = actionsEnabled && !leaving

    val shieldUp: Boolean get() = !actionsEnabled || leaving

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

    fun onContentFadedOut() {
        if (phase != IslandPhase.CLOSING_FADE) return
        startShrinking()
    }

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
