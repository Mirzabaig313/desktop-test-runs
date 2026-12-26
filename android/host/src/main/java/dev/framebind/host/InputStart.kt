package dev.framebind.host

/** What a start of input (`REQUEST_START_INPUT`, `REQUEST_RESTART_INPUT`) does to the keyboard. */
internal object InputStart {
    /**
     * Whether to show the keyboard: only when the focus moved to the field and the keyboard is
     * hidden. A restart on the field that had the focus (its text or config changed) leaves a
     * keyboard the user closed closed.
     */
    fun showsKeyboard(focusMoved: Boolean, imeVisible: Boolean): Boolean =
        focusMoved && !imeVisible
}
