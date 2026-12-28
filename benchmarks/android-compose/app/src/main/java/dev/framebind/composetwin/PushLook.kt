package dev.framebind.composetwin

object PushLook {
    const val DIM = 0.3f

    const val SPRING_STIFFNESS = 700f
    const val SPRING_DAMPING_RATIO = 1f

    const val COVER_THRESHOLD = 0.001f

    fun paintsBackground(page: Screen): Boolean = page.parent != null

    fun canBeCovered(page: Screen): Boolean = Screen.entries.any { it.parent == page }

    fun coverOf(visible: Boolean): Float = if (visible) 0f else 1f

    fun dimAlpha(cover: Float): Float {
        if (!cover.isFinite()) return 0f
        val alpha = DIM * cover.coerceIn(0f, 1f)
        return Math.round(alpha * 255f) / 255f
    }
}
