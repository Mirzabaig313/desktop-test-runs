package dev.framebind.composetwin

/**
 * What a push draws besides the slide (`crates/framebind-widgets/src/navigator/mod.rs`): the pushed
 * page is opaque, painted on the theme background, and the page below is dimmed by [DIM] times
 * how much of it the pushed page covers. The twin draws that dim as black over the page below;
 * since 2026-12-05 the gallery darkens the page's own colours by the same amount. The gallery's
 * cover is the pushed page's visible fraction, which is the slide's own progress, so the cover
 * here rides the slide's transition and spring.
 */
object PushLook {
    /** The black over the page below a fully pushed one. */
    const val DIM = 0.3f

    /** The slide's spring, the gallery's SNAPPY values; the cover runs on the same one. */
    const val SPRING_STIFFNESS = 700f
    const val SPRING_DAMPING_RATIO = 1f

    /**
     * The cover spring's rest threshold, about one pixel of a 1,080 px slide, as the slide's own
     * `IntOffset.VisibilityThreshold`: Compose's default of 0.01 would stop the dim a few frames
     * before the slide ends.
     */
    const val COVER_THRESHOLD = 0.001f

    /** Whether the page paints the theme background: a pushed page does, a root does not. */
    fun paintsBackground(page: Screen): Boolean = page.parent != null

    /** Whether some page is pushed over [page], so it has a dim to draw. */
    fun canBeCovered(page: Screen): Boolean = Screen.entries.any { it.parent == page }

    /**
     * The cover a page below has at the ends of its transition: 0 while it is shown (entering
     * back in on a pop, or at rest), 1 while it is out of the way (leaving on a push).
     */
    fun coverOf(visible: Boolean): Float = if (visible) 0f else 1f

    /**
     * The alpha of the black over the page below for a [cover] from 0 to 1, in the 8-bit steps
     * the gallery draws it in. A cover outside 0 to 1 is clamped and one that is not a number
     * dims nothing, as the gallery's `Screen::cover`.
     */
    fun dimAlpha(cover: Float): Float {
        if (!cover.isFinite()) return 0f
        val alpha = DIM * cover.coerceIn(0f, 1f)
        return Math.round(alpha * 255f) / 255f
    }
}
