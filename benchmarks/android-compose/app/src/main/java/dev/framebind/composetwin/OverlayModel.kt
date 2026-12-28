package dev.framebind.composetwin

object OverlayModel {
    const val BUTTON_LABEL = "Protected button"

    fun afterTap(count: Int): Int = count + 1

    fun counterLine(count: Int): String = "Taps: ${count.coerceAtLeast(0)}"
}
