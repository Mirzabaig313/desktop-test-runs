package dev.framebind.host

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * `HostActivity`'s request and back codes and request slots, against the list both sides
 * share: `src/test/resources/request-and-back-codes.txt`, which the Rust test
 * `framebind-android/src/ime/tests/request_codes.rs` reads against `ime/request.rs` and
 * `framebind-host/src/host/mod.rs`.
 */
class RequestAndBackCodesTest {
    /** The shared list as name and value; fails on a malformed line or a name written twice. */
    private fun sharedList(): Map<String, Long> {
        val text = javaClass.getResource("/request-and-back-codes.txt")?.readText()
            ?: error("request-and-back-codes.txt is not on the test classpath")
        val codes = linkedMapOf<String, Long>()
        for (line in text.lines()) {
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(" = ")
            check(parts.size == 2) { "\"$line\" is not `NAME = value`" }
            val value = parts[1].toLongOrNull() ?: error("\"$line\"'s value is not a whole number")
            check(codes.put(parts[0], value) == null) { "${parts[0]} is listed twice" }
        }
        return codes
    }

    /** Every Kotlin constant the shared list names, with its value. */
    private val kotlinCodes: Map<String, Long> = mapOf(
        "REQUEST_ARRAY_LENGTH" to HostActivity.REQUEST_ARRAY_LENGTH,
        "REQUEST_NONE" to HostActivity.REQUEST_NONE,
        "REQUEST_START_INPUT" to HostActivity.REQUEST_START_INPUT,
        "REQUEST_HIDE_KEYBOARD" to HostActivity.REQUEST_HIDE_KEYBOARD,
        "REQUEST_SELECTION_CHANGED" to HostActivity.REQUEST_SELECTION_CHANGED,
        "REQUEST_COPY" to HostActivity.REQUEST_COPY,
        "REQUEST_CLEAR_CLIPBOARD" to HostActivity.REQUEST_CLEAR_CLIPBOARD,
        "REQUEST_PASTE" to HostActivity.REQUEST_PASTE,
        "REQUEST_SHOW_KEYBOARD" to HostActivity.REQUEST_SHOW_KEYBOARD,
        "REQUEST_FLING_START" to HostActivity.REQUEST_FLING_START,
        "REQUEST_FLING_STOP" to HostActivity.REQUEST_FLING_STOP,
        "REQUEST_RESTART_INPUT" to HostActivity.REQUEST_RESTART_INPUT,
        "REQUEST_OPEN_URL" to HostActivity.REQUEST_OPEN_URL,
        "REQUEST_SHARE_TEXT" to HostActivity.REQUEST_SHARE_TEXT,
        "REQUEST_HAPTIC" to HostActivity.REQUEST_HAPTIC,
        "REQUEST_OPEN_APP_SETTINGS" to HostActivity.REQUEST_OPEN_APP_SETTINGS,
        "REQUEST_AUTOFILL_ENTER" to HostActivity.REQUEST_AUTOFILL_ENTER,
        "REQUEST_AUTOFILL_EXIT" to HostActivity.REQUEST_AUTOFILL_EXIT,
        "REQUEST_AUTOFILL_CANCEL" to HostActivity.REQUEST_AUTOFILL_CANCEL,
        "SLOT_SELECTION_START" to HostActivity.SLOT_SELECTION_START,
        "SLOT_SELECTION_END" to HostActivity.SLOT_SELECTION_END,
        "SLOT_COMPOSING_START" to HostActivity.SLOT_COMPOSING_START,
        "SLOT_COMPOSING_END" to HostActivity.SLOT_COMPOSING_END,
        "SLOT_COPY_SENSITIVE" to HostActivity.SLOT_COPY_SENSITIVE,
        "SLOT_COPY_SERIAL" to HostActivity.SLOT_COPY_SERIAL,
        "SLOT_CLEAR_CLIPBOARD_SERIAL" to HostActivity.SLOT_CLEAR_CLIPBOARD_SERIAL,
        "SLOT_FLING_ID" to HostActivity.SLOT_FLING_ID,
        "SLOT_FLING_SPEED_PX" to HostActivity.SLOT_FLING_SPEED_PX,
        "SLOT_FLING_AXIS" to HostActivity.SLOT_FLING_AXIS,
        "SLOT_FLING_UP_NS" to HostActivity.SLOT_FLING_UP_NS,
        "SLOT_HAPTIC_KIND" to HostActivity.SLOT_HAPTIC_KIND,
        "SLOT_AUTOFILL_ID" to HostActivity.SLOT_AUTOFILL_ID,
        "HAPTIC_TAP" to HostActivity.HAPTIC_TAP,
        "HAPTIC_LONG_PRESS" to HostActivity.HAPTIC_LONG_PRESS,
        "HAPTIC_SELECTION" to HostActivity.HAPTIC_SELECTION,
        "HAPTIC_TOGGLE_ON" to HostActivity.HAPTIC_TOGGLE_ON,
        "HAPTIC_TOGGLE_OFF" to HostActivity.HAPTIC_TOGGLE_OFF,
        "HAPTIC_CONFIRM" to HostActivity.HAPTIC_CONFIRM,
        "HAPTIC_REJECT" to HostActivity.HAPTIC_REJECT,
        "HAPTIC_THRESHOLD" to HostActivity.HAPTIC_THRESHOLD,
        "BACK_STARTED" to HostActivity.BACK_STARTED,
        "BACK_PROGRESS" to HostActivity.BACK_PROGRESS,
        "BACK_CANCELLED" to HostActivity.BACK_CANCELLED,
        "BACK_INVOKED" to HostActivity.BACK_INVOKED,
        "EDGE_NONE" to HostActivity.EDGE_NONE,
    ).mapValues { it.value.toLong() }

    @Test
    fun theKotlinCodesEqualTheSharedList() {
        val shared = sharedList()
        for ((name, value) in shared) {
            assertEquals("Kotlin's $name against the shared list", value, kotlinCodes[name])
        }
        for (name in kotlinCodes.keys) {
            check(name in shared) { "$name is not in the shared list" }
        }
    }

    private val activity = RepositoryFile(
        "android/host/src/main/java/dev/framebind/host/HostActivity.kt",
    )

    /**
     * A code added to `HostActivity` without the shared list fails here, so a code cannot
     * cross JNI unchecked.
     */
    @Test
    fun everyRequestSlotAndBackCodeIsInTheSharedList() {
        val declared = Regex("""^\s*(?:private |internal )?const val (\w+) =""")
        val found = activity.text.lines()
            .mapNotNull { declared.find(it)?.groupValues?.get(1) }
            .filter { name ->
                listOf("REQUEST_", "SLOT_", "HAPTIC_", "BACK_", "EDGE_NONE")
                    .any { name.startsWith(it) }
            }
        assertEquals("the codes found: $found", kotlinCodes.size, found.size)
        val shared = sharedList()
        for (name in found) check(name in shared) { "$name is not in the shared list" }
    }

    /**
     * `handleRequest` reads each kind's numbers from the slots Rust writes them to, in the
     * order its calls take them, and no number by a literal index.
     */
    @Test
    fun eachRequestKindReadsItsOwnSlots() {
        val text = activity.text
        val literal = Regex("""request\[(\d+)]""").findAll(text).map { it.groupValues[1] }
        check(literal.all { it == "0" }) { "a request number read by index: ${literal.toList()}" }

        val body = text.substringAfter("private fun handleRequest(", "")
            .substringBefore("\n    }\n")
        check(body.isNotEmpty()) { "HostActivity.kt has no handleRequest" }
        val branch = Regex("""^\s*(REQUEST_\w+(?:, REQUEST_\w+)*) ->""", RegexOption.MULTILINE)
        val heads = branch.findAll(body).toList()
        val reads = heads.mapIndexed { i, head ->
            val end = heads.getOrNull(i + 1)?.range?.first ?: body.length
            val slots = Regex("""request\[(SLOT_\w+)]""")
                .findAll(body.substring(head.range.last, end))
                .map { it.groupValues[1] }.toList()
            head.groupValues[1] to slots
        }.toMap()
        val selection = listOf(
            "SLOT_SELECTION_START", "SLOT_SELECTION_END",
            "SLOT_COMPOSING_START", "SLOT_COMPOSING_END",
        )
        val want = mapOf(
            "REQUEST_FLING_START" to listOf(
                "SLOT_FLING_ID", "SLOT_FLING_SPEED_PX", "SLOT_FLING_AXIS", "SLOT_FLING_UP_NS",
            ),
            "REQUEST_FLING_STOP" to listOf("SLOT_FLING_ID"),
            "REQUEST_START_INPUT, REQUEST_RESTART_INPUT" to emptyList(),
            "REQUEST_SHOW_KEYBOARD" to emptyList(),
            "REQUEST_HIDE_KEYBOARD" to emptyList(),
            "REQUEST_SELECTION_CHANGED" to selection,
            "REQUEST_COPY" to listOf("SLOT_COPY_SERIAL", "SLOT_COPY_SENSITIVE"),
            "REQUEST_CLEAR_CLIPBOARD" to listOf("SLOT_CLEAR_CLIPBOARD_SERIAL"),
            "REQUEST_PASTE" to emptyList(),
            "REQUEST_OPEN_URL" to emptyList(),
            "REQUEST_SHARE_TEXT" to emptyList(),
            "REQUEST_HAPTIC" to listOf("SLOT_HAPTIC_KIND"),
            "REQUEST_OPEN_APP_SETTINGS" to emptyList(),
            "REQUEST_AUTOFILL_ENTER" to listOf("SLOT_AUTOFILL_ID"),
            "REQUEST_AUTOFILL_EXIT" to listOf("SLOT_AUTOFILL_ID"),
            "REQUEST_AUTOFILL_CANCEL" to emptyList(),
        )
        assertEquals(want, reads)
    }

    /** The host actions' started gate runs before their arms, so a start after `onStop` drops. */
    @Test
    fun theStartedGateComesBeforeTheActionArms() {
        val body = activity.text.substringAfter("private fun handleRequest(", "")
        val gate = body.indexOf("if (!PlatformActions.runs(kind, started)) return")
        val arm = body.indexOf("REQUEST_OPEN_URL ->")
        check(gate >= 0) { "handleRequest has no started gate" }
        check(arm >= 0 && gate < arm) { "the started gate is not before the action arms" }
    }

    @Test
    fun everySlotFitsTheRequestArray() {
        for ((name, slot) in kotlinCodes.filterKeys { it.startsWith("SLOT_") }) {
            check(slot in 1 until HostActivity.REQUEST_ARRAY_LENGTH) { "$name is $slot" }
        }
    }
}
