package dev.framebind.lab.energy

import android.graphics.PointF

/**
 * What an arm does with the screen outside its measured window, with the accessibility
 * connection on: waiting for a node, finding the fixed tap positions of the heavy screens (the
 * window then taps those positions with no accessibility on), and checking the end state.
 */
internal class ScreenSteps(
    private val reader: ScreenReader,
    private val newInput: () -> ProbeInput,
) {
    /** Whether the screen ended as the workload leaves it, and the numbers behind it. */
    class EndState(val ok: Boolean, val details: String)

    /**
     * Waits for the node labelled exactly [label] (up to [NODE_ATTEMPTS] tries) and logs
     * `<word>_found` and `<word>_attempts`. Null when it did not appear.
     */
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

    /**
     * Sheets: finds "Done", taps it once, finds "Close" in any window (a Compose dialog is a
     * window of its own), taps it once, and checks that the dialog is gone and "Done" is back.
     * Returns the positions of "Done" and "Close", or null when a step failed.
     */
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

    /**
     * Transition: finds "Card 1" and the topmost "Open", does one Open and Back, and checks that
     * "Card 1" shows again. Returns the position of that "Open", or null when a step failed.
     */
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

    /**
     * The end state after the window, as the workload should leave it: the feed shown (cards on
     * screen) for the feed, S6 and the transition, with "Card 1" for the transition; the sheet
     * shown ("Done" and "Card 1" on screen) and no dialog ("Close" absent) for the sheets; rows
     * for the List arms; nothing to check for the floor.
     */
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
        // About the island's enter (0.99 s at 120 Hz, 1.5 s at 60 Hz on the default spring): the
        // "Close" lookup needs the button enabled and in place, which the island gives from its
        // latch at 0.38 s (the card is laid out at rest from the first frame), and its 0.57 s
        // exit ends inside the second wait.
        const val DIALOG_SETTLE_MS = 1_000L
        const val PAGE_SETTLE_MS = 2_000L
    }
}
