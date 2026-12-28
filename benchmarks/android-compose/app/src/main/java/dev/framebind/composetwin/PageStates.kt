package dev.framebind.composetwin

object PageStates {
    fun droppedOnMove(from: Screen, to: Screen): Screen? = if (from.parent == to) from else null
}
