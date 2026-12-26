package dev.framebind.nativetwin

import android.view.View

/** A screen of the stack: its view and its own [Ui], whose bindings follow the theme. */
abstract class Page(val ui: Ui) {
    abstract val view: View

    /** Popped: the page drops its state (as the gallery frees a popped screen's scope). */
    open fun onRemoved() {}
}
