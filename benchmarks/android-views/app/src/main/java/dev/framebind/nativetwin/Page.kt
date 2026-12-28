package dev.framebind.nativetwin

import android.view.View

abstract class Page(val ui: Ui) {
    abstract val view: View

    open fun onRemoved() {}
}
