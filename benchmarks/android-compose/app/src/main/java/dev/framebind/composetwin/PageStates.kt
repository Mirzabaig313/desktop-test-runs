package dev.framebind.composetwin

/**
 * Which page's saved state the page stack drops on a move. A popped page's state belongs to
 * that page instance, so List and the text page open at the top each time, as the gallery's and
 * the twin's do; a covered page (Home under List, the feed under the text page) keeps its state,
 * as a navigation library keeps it.
 */
object PageStates {
    /** The page whose saved state goes when the stack moves from [from] to [to], or null. */
    fun droppedOnMove(from: Screen, to: Screen): Screen? = if (from.parent == to) from else null
}
