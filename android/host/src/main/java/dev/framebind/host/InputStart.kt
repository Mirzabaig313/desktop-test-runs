package dev.framebind.host

internal object InputStart {
    /**
     * Only when the focus moved to the field. A restart on the same field, after its text or config
     * changed, leaves a keyboard closed that the user closed.
     */
    fun showsKeyboard(focusMoved: Boolean, imeVisible: Boolean): Boolean =
        focusMoved && !imeVisible
}
