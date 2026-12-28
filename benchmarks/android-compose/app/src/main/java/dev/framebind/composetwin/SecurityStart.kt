package dev.framebind.composetwin

object SecurityStart {
    fun fromExtra(value: String?): Screen? = when (value) {
        "clipboard" -> Screen.CLIPBOARD
        "overlay" -> Screen.OVERLAY
        else -> null
    }

    fun resolve(value: String?): Screen = fromExtra(value) ?: StartScreen.fromExtra(value)
}
