package dev.framebind.composetwin

/**
 * The sheets page's fixture, copied from crates/framebind-gallery/src/scene_set/sheets.rs (scene
 * S3) and the gallery's `dialog` widget: the sheet's share of the height, its text, the dialog's
 * text and its widest card. Plain Kotlin, so the JVM tests can read it.
 */
object SheetsModel {
    const val SHEET_FRACTION = 0.6f
    const val SHEET_TITLE = "Sheet"
    const val SHEET_BODY = "An opaque sheet over the lower part of the page."
    const val SHEET_BUTTON = "Done"
    const val DIALOG_TITLE = "Fixture dialog"
    const val DIALOG_BODY = "A dialog over the sheet and the cards."
    const val DIALOG_BUTTON = "Close"
    const val DIALOG_MAX_WIDTH_DP = 560f
}
