package dev.framebind.composetwin

/**
 * The `open` extra values of the two pages of the part S comparison: `clipboard` and `overlay`
 * start on that page alone (no Home under it). Any other value is not theirs and goes to
 * [StartScreen]. Plain Kotlin, so the JVM tests can read it.
 */
object SecurityStart {
    fun fromExtra(value: String?): Screen? = when (value) {
        "clipboard" -> Screen.CLIPBOARD
        "overlay" -> Screen.OVERLAY
        else -> null
    }

    /** The first screen for the extra [value]: these two pages, else [StartScreen]'s. */
    fun resolve(value: String?): Screen = fromExtra(value) ?: StartScreen.fromExtra(value)
}
