package dev.framebind.composetwin

/**
 * Which screen the app shows first. The intent's string extra `open` with the value `feed`,
 * `sheets`, `sheets-island`, `transition`, `live-update`, `controls`, `https`, `platform`,
 * `images`, `glass`, `mixed`, `refresh`, `grid` or `sections` (the last four are the Lists page's
 * screens) starts on that page alone (no Home under it); no extra, or any other value, starts on Home.
 * Plain Kotlin, so the JVM tests can read it.
 */
object StartScreen {
    const val EXTRA_OPEN = "open"

    fun fromExtra(value: String?): Screen = when (value) {
        "feed" -> Screen.FEED
        "sheets" -> Screen.SHEETS
        "sheets-island" -> Screen.SHEETS_ISLAND
        "transition" -> Screen.TRANSITION
        "live-update" -> Screen.LIVE_UPDATE
        "controls" -> Screen.CONTROLS
        "https" -> Screen.HTTPS
        "platform" -> Screen.PLATFORM
        "images" -> Screen.IMAGES
        "mixed" -> Screen.MIXED
        "refresh" -> Screen.REFRESH
        "grid" -> Screen.GRID
        "sections" -> Screen.SECTIONS
        "glass" -> Screen.GLASS
        else -> Screen.HOME
    }
}
