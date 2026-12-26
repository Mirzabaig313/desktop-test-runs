package dev.framebind.composetwin

/**
 * The overlay page's plain Kotlin (part S, task 19, G7): the fixed texts a `uiautomator` dump
 * reads, and the counter's step.
 */
object OverlayModel {
    const val BUTTON_LABEL = "Protected button"

    fun afterTap(count: Int): Int = count + 1

    fun counterLine(count: Int): String = "Taps: ${count.coerceAtLeast(0)}"
}
