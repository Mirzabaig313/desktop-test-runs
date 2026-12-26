package dev.framebind.composetwin

/**
 * The Feed page's fixture, copied from crates/framebind-gallery/src/scene_set/feed.rs (scene S2):
 * the number of cards and the text of each. Plain Kotlin, so the JVM tests can read it.
 */
object FeedModel {
    const val CARDS = 12
    const val FIRST_LINE = "A first line of fixed fixture text, long enough to wrap once."
    const val SECOND_LINE = "A second line, shorter."
    const val BUTTON = "Open"

    fun title(n: Int): String = "Card $n"
}
