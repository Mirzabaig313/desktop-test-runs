package dev.framebind.composetwin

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
