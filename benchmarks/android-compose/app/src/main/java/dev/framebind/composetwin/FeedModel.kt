package dev.framebind.composetwin

object FeedModel {
    const val CARDS = 12
    const val FIRST_LINE = "A first line of fixed fixture text, long enough to wrap once."
    const val SECOND_LINE = "A second line, shorter."
    const val BUTTON = "Open"

    fun title(n: Int): String = "Card $n"
}
