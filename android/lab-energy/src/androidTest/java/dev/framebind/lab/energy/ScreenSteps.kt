package dev.framebind.lab.energy

import android.graphics.PointF

/**
 * The screen outside the measured window: waiting for nodes, finding tap positions and checking the
 * end state.
 */
internal class ScreenSteps(
    private val reader: ScreenReader,
    private val newInput: () -> ProbeInput,
) {
    class EndState(val ok: Boolean, val details: String)

    fun waitFor(label: String, log: StringBuilder, word: String): ScreenReader.Found? {
        var found = reader.findNamed(label)
        var attempts = 1
        while (found == null && attempts < NODE_ATTEMPTS) {
            Thread.sleep(NODE_RETRY_MS)
            found = reader.findNamed(label)
            attempts++
        }
        log.appendLine("${word}_found=${flag(found != null)} ${word}_attempts=$attempts")
        return found
    }

    /** Does one Done and Close and returns their positions, or null. */
    fun prepareSheets(log: StringBuilder): List<PointF>? {
        val done = waitFor("Done", log, "sheets_done")?.let(::center) ?: return null
        val input = newInput()
        input.tap(done)
        Thread.sleep(DIALOG_SETTLE_MS)
        val close = waitFor("Close", log, "sheets_close")?.let(::center) ?: return null
        input.tap(close)
        Thread.sleep(DIALOG_SETTLE_MS)
        val closed = reader.findNamed("Close") == null && reader.findNamed("Done") != null
        log.appendLine("sheets_dry_ok=${flag(closed)}")
        return if (closed) listOf(done, close) else null
    }

    /** Does one Open and Back and returns Open's position, or null. */
    fun prepareTransition(log: StringBuilder): List<PointF>? {
        waitFor("Card 1", log, "transition_card") ?: return null
        val open = reader.findTopmost("Open")
        log.appendLine("transition_open_found=${flag(open != null)}")
        val point = open?.let(::center) ?: return null
        val input = newInput()
        input.tap(point)
        Thread.sleep(PAGE_SETTLE_MS)
        input.back()
        Thread.sleep(PAGE_SETTLE_MS)
        val back = reader.findNamed("Card 1") != null
        log.appendLine("transition_dry_ok=${flag(back)}")
        return if (back) listOf(point) else null
    }

    fun endState(kind: ArmKind): EndState {
        val card1 = reader.findNamed("Card 1") != null
        val done = reader.findNamed("Done") != null
        val close = reader.findNamed("Close") != null
        val cards = reader.firstVisible("Card") != null
        val rows = reader.firstVisible("Row") != null
        val ok = when (kind) {
            ArmKind.SHEETS -> done && !close && card1
            ArmKind.TRANSITION -> card1
            ArmKind.FEED_FLINGS, ArmKind.SPINNER_REST -> cards
            ArmKind.LIST_FLINGS, ArmKind.LIST_REST -> rows
            ArmKind.FLOOR -> true
        }
        val details = "end_card1=${flag(card1)} end_done=${flag(done)} end_close=${flag(close)}"
        return EndState(ok, details)
    }

    private fun center(found: ScreenReader.Found) =
        PointF(found.bounds.exactCenterX(), found.bounds.exactCenterY())

    private fun flag(value: Boolean) = if (value) 1 else 0

    private companion object {
        const val NODE_ATTEMPTS = 12
        const val NODE_RETRY_MS = 500L
        // Long enough for the island's enter and exit animations.
        const val DIALOG_SETTLE_MS = 1_000L
        const val PAGE_SETTLE_MS = 2_000L
    }
}
