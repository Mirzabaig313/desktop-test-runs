package dev.framebind.host

import dev.framebind.host.plugin.MAX_QUEUED_BYTES
import dev.framebind.host.plugin.MAX_QUEUED_CALLS
import dev.framebind.host.plugin.PluginBridge
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The code lists and limits that Kotlin and Rust keep by hand on both sides of JNI, each
 * compared with its Rust twin as written in the Rust source. The Rust test
 * `framebind-android/src/ime/tests/kotlin_twins.rs` reads this side's sources the same way, so
 * a value changed on one side only fails a test on both. Where the twins' names differ, each
 * test lists the pairs. The request and back codes have one shared list instead
 * (`RequestAndBackCodesTest`). A private Kotlin constant is read from its own source too:
 * reflection would run the class's initializer against the Android stubs.
 */
class JniTwinsTest {
    private fun kotlin(name: String) =
        RepositoryFile("android/host/src/main/java/dev/framebind/host/$name")

    private val ime = RepositoryFile("crates/framebind-android/src/ime/mod.rs")
    private val request = RepositoryFile("crates/framebind-android/src/ime/request.rs")
    private val host = RepositoryFile("crates/framebind-android/src/host/mod.rs")
    private val hostAutofill = RepositoryFile("crates/framebind-android/src/host/autofill.rs")
    private val hostFling = RepositoryFile("crates/framebind-android/src/host/fling.rs")
    private val hostValues = RepositoryFile("crates/framebind-android/src/host/values.rs")
    private val pluginNative = RepositoryFile("crates/framebind-host/src/plugin_native/mod.rs")
    private val utf16 = RepositoryFile("crates/framebind-host/src/utf16/mod.rs")
    private val coreFlingHost = RepositoryFile("crates/framebind-core/src/fling/host.rs")
    private val coreTextInput = RepositoryFile("crates/framebind-core/src/text_input/mod.rs")
    private val textEdit = RepositoryFile("crates/framebind-text/src/edit/mod.rs")

    /** How many lines of [source], trimmed, are [line]. */
    private fun countLines(source: RepositoryFile, line: String) =
        source.text.lineSequence().count { it.trim() == line }

    /**
     * What follows the one head of [heads] that starts a line of [sources], indent trimmed.
     * Fails unless exactly one line in all of [sources] matches.
     */
    private fun afterHead(
        sources: List<RepositoryFile>,
        name: String,
        heads: List<String>,
    ): String {
        val found = sources.flatMap { source ->
            source.text.lineSequence()
                .map { it.trimStart() }
                .mapNotNull { line ->
                    heads.firstOrNull { line.startsWith(it) }?.let(line::removePrefix)
                }
                .toList()
        }
        return found.singleOrNull()
            ?: error("${sources.map { it.path }} have ${found.size} lines for $name, not one")
    }

    /**
     * The value of `const <name>: <type> = …;` in one of [sources], any visibility, as a
     * [Long] or a [Double] (see [evaluate]). A name in the value is looked up in [sources] too.
     */
    private fun rustValue(sources: List<RepositoryFile>, name: String): Number {
        val heads = listOf("", "pub ", "pub(crate) ").map { "${it}const $name: " }
        val value = afterHead(sources, name, heads).substringAfter(" = ", "")
        check(value.endsWith(";")) { "$name's line does not end with ` = <value>;`" }
        return evaluate(value.removeSuffix(";").trim()) { rustValue(sources, it) }
    }

    private fun rustConst(sources: List<RepositoryFile>, name: String) =
        rustValue(sources, name).toDouble()

    private fun rustConst(source: RepositoryFile, name: String) = rustConst(listOf(source), name)

    /** The value of `const val <name> = …` in [source], `private` or `internal` too. */
    private fun kotlinValue(source: RepositoryFile, name: String): Number {
        val heads = listOf("", "private ", "internal ").map { "${it}const val $name = " }
        return evaluate(afterHead(listOf(source), name, heads).trim()) { kotlinValue(source, it) }
    }

    private fun kotlinConst(source: RepositoryFile, name: String) =
        kotlinValue(source, name).toDouble()

    /**
     * A constant's value as the two sources write them: operands (a number: decimal with `_`,
     * hex, a float, a Kotlin `L` or `f` suffix, a leading `-`; or a constant resolved by
     * [resolve]) joined by `*` and `/`, or by `<<` and Kotlin's `shl`, folded left to right in
     * whole numbers ([Long]) as both languages do (`/` truncates). A float literal is a
     * [Double]. Any other shape (another operator, the two groups mixed, an operator on a
     * float) fails the test, so a value this test cannot read never passes unchecked.
     */
    private fun evaluate(expr: String, resolve: (String) -> Number): Number {
        val tokens = expr.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
        check(tokens.size % 2 == 1) { "\"$expr\" is empty or ends with an operator" }
        val ops = tokens.filterIndexed { i, _ -> i % 2 == 1 }
        check(ops.all { it == "<<" || it == "shl" } || ops.all { it == "*" || it == "/" }) {
            "\"$expr\" has an operator this test does not read, or mixes shifts with * or /"
        }
        var value = operand(tokens[0], resolve)
        for (i in 1 until tokens.size step 2) {
            val a = value
            val b = operand(tokens[i + 1], resolve)
            check(a is Long && b is Long) { "\"$expr\" applies an operator to a float" }
            value = when (tokens[i]) {
                "*" -> Math.multiplyExact(a, b)
                "/" -> a / b
                else -> {
                    check(b in 0L..62L) { "\"$expr\" shifts by $b" }
                    check(a.shl(b.toInt()).shr(b.toInt()) == a) { "\"$expr\" overflows" }
                    a.shl(b.toInt())
                }
            }
        }
        return value
    }

    /** One operand of [evaluate]: a constant's name, or a number literal. */
    private fun operand(token: String, resolve: (String) -> Number): Number {
        if (token.first().isUpperCase()) return resolve(token)
        val negative = token.startsWith("-")
        val digits = token.removePrefix("-").replace("_", "")
        val value: Number? = when {
            digits.startsWith("0x") -> digits.removePrefix("0x").toLongOrNull(16)
            "." in digits || digits.endsWith("f") -> digits.removeSuffix("f").toDoubleOrNull()
            else -> digits.removeSuffix("L").toLongOrNull()
        }
        return when (value) {
            is Long -> if (negative) -value else value
            is Double -> if (negative) -value else value
            else -> error("\"$token\" is not a value this test reads")
        }
    }

    private fun literal(expr: String): Number = evaluate(expr) {
        if (it == "FOUR") 4L else error("$it is not a test constant")
    }

    @Test
    fun constantValuesFoldLeftToRightInWholeNumbers() {
        assertEquals("(8 / 4) / 2, not 8 / (4 / 2)", 1L, literal("8 / 4 / 2"))
        assertEquals("integer division truncates", 3L, literal("7 / 2"))
        assertEquals(1L, literal("2 * 3 / 4"))
        assertEquals(524_288L, literal("512 * 1024"))
        assertEquals(16L shl 20, literal("16L shl 20"))
        assertEquals(1L shl 20, literal("1 << 20"))
        assertEquals(32L, literal("FOUR * 8"))
        assertEquals(-1L, literal("-1"))
        assertEquals(0x2_0000L, literal("0x2_0000"))
        assertEquals(60_000L, literal("60_000L"))
        assertEquals(60_000.0, literal("60_000.0"))
        assertEquals(1.0, literal("1f"))
    }

    @Test
    fun aConstantValueThisTestCannotReadFails() {
        for (expr in listOf("1 + 2", "2 * 1 << 3", "1.5 * 2", "4 /", "4 / 0", "x", "", "FIVE")) {
            val read = runCatching { literal(expr) }
            check(read.isFailure) { "\"$expr\" was read as ${read.getOrNull()}" }
        }
    }

    /** Asserts each Kotlin value equals the value [rust] reads for its Rust twin's name. */
    private fun assertTwins(rust: (String) -> Double, pairs: List<Pair<Number, String>>) {
        for ((kotlin, rustName) in pairs) {
            assertEquals("Rust's $rustName", rust(rustName), kotlin.toDouble(), 0.0)
        }
    }

    private fun inIme(name: String) = rustConst(ime, name)

    @Test
    fun imeOpCodesEqualTheirRustTwins() = assertTwins(
        ::inIme,
        listOf(
            RustInputConnection.OP_COMMIT to "OP_COMMIT",
            RustInputConnection.OP_COMPOSE to "OP_COMPOSE",
            RustInputConnection.OP_COMPOSE_REGION to "OP_COMPOSE_REGION",
            RustInputConnection.OP_FINISH_COMPOSING to "OP_FINISH_COMPOSING",
            RustInputConnection.OP_DELETE_SURROUNDING to "OP_DELETE_SURROUNDING",
            RustInputConnection.OP_DELETE_SURROUNDING_CODE_POINTS to
                "OP_DELETE_SURROUNDING_CODE_POINTS",
            RustInputConnection.OP_SET_SELECTION to "OP_SET_SELECTION",
            RustInputConnection.OP_BEGIN_BATCH to "OP_BEGIN_BATCH",
            RustInputConnection.OP_END_BATCH to "OP_END_BATCH",
            RustInputConnection.OP_ACTION to "OP_ACTION",
            RustInputConnection.OP_MENU to "OP_MENU",
            RustInputConnection.OP_RESET to "OP_RESET",
        ),
    )

    @Test
    fun menuActionsEqualTheirRustTwins() = assertTwins(
        ::inIme,
        listOf(
            RustInputConnection.MENU_CUT to "MENU_CUT",
            RustInputConnection.MENU_COPY to "MENU_COPY",
            RustInputConnection.MENU_PASTE to "MENU_PASTE",
            RustInputConnection.MENU_SELECT_ALL to "MENU_SELECT_ALL",
        ),
    )

    @Test
    fun textQueriesEqualTheirRustTwins() = assertTwins(
        ::inIme,
        listOf(
            RustInputConnection.TEXT_BEFORE to "TEXT_BEFORE",
            RustInputConnection.TEXT_AFTER to "TEXT_AFTER",
            RustInputConnection.TEXT_SELECTED to "TEXT_SELECTED",
        ),
    )

    @Test
    fun keyAnswerBitsEqualTheirRustTwins() = assertTwins(
        ::inIme,
        listOf(RustBridge.KEY_HANDLED to "KEY_HANDLED", RustBridge.KEY_FRAME to "KEY_FRAME"),
    )

    @Test
    fun replyStatusesEqualTheirRustTwins() = assertTwins(
        { rustConst(pluginNative, it) },
        listOf(
            PluginBridge.REPLY_OK to "REPLY_OK",
            PluginBridge.REPLY_UNKNOWN_METHOD to "REPLY_UNKNOWN_METHOD",
            PluginBridge.REPLY_BAD_MESSAGE to "REPLY_BAD_MESSAGE",
            PluginBridge.REPLY_PLUGIN_ERROR to "REPLY_PLUGIN_ERROR",
            PluginBridge.REPLY_MISSING to "REPLY_MISSING",
            PluginBridge.REPLY_HOST_GONE to "REPLY_HOST_GONE",
            PluginBridge.REPLY_TOO_LARGE to "REPLY_TOO_LARGE",
            PluginBridge.REPLY_BUSY to "REPLY_BUSY",
        ),
    )

    /** Kotlin's kinds are private to `PluginBridge`, so they are read from its source. */
    @Test
    fun messageKindsEqualTheirRustTwins() {
        val bridge = kotlin("plugin/PluginBridge.kt")
        assertTwins(
            { rustConst(pluginNative, it) },
            listOf("KIND_CALL", "KIND_CANCEL", "KIND_LISTEN", "KIND_UNLISTEN")
                .map { kotlinConst(bridge, it) to it },
        )
    }

    @Test
    fun flingAxesEqualTheirRustTwins() = assertTwins(
        { rustConst(request, it) },
        listOf(
            PlatformFlings.AXIS_VERTICAL to "FLING_AXIS_VERTICAL",
            PlatformFlings.AXIS_HORIZONTAL to "FLING_AXIS_HORIZONTAL",
        ),
    )

    @Test
    fun flingStatesEqualTheirRustTwins() = assertTwins(
        { rustConst(hostFling, it) },
        listOf(
            PlatformFlings.STATE_MOVING to "STATE_MOVING",
            PlatformFlings.STATE_FINISHED to "STATE_FINISHED",
        ),
    )

    /** `MAX_SAMPLE_FLOATS` multiplies by `framebind-core`'s `MAX_HOST_FLINGS`. */
    @Test
    fun flingSampleSizesEqualTheirRustTwins() = assertTwins(
        { rustConst(listOf(hostFling, coreFlingHost), it) },
        listOf(
            PlatformFlings.SAMPLE_FLOATS to "SAMPLE_FLOATS",
            PlatformFlings.MAX_SAMPLE_FLOATS to "MAX_SAMPLE_FLOATS",
        ),
    )

    @Test
    fun theFlingCountEqualsItsRustTwin() = assertTwins(
        { rustConst(coreFlingHost, it) },
        listOf(PlatformFlings.MAX_FLINGS to "MAX_HOST_FLINGS"),
    )

    /** The slots of `nativeAutofillFields`' array and its bound. */
    @Test
    fun autofillSlotsEqualTheirRustTwins() = assertTwins(
        { rustConst(hostAutofill, it) },
        listOf(
            HostAutofill.FIELD_ID to "FIELD_ID",
            HostAutofill.FIELD_HINT to "FIELD_HINT",
            HostAutofill.FIELD_INPUT_TYPE to "FIELD_INPUT_TYPE",
            HostAutofill.FIELD_LEFT to "FIELD_LEFT",
            HostAutofill.FIELD_TOP to "FIELD_TOP",
            HostAutofill.FIELD_WIDTH to "FIELD_WIDTH",
            HostAutofill.FIELD_HEIGHT to "FIELD_HEIGHT",
            HostAutofill.FIELD_FOCUSED to "FIELD_FOCUSED",
            HostAutofill.FIELD_INTS to "FIELD_INTS",
            HostAutofill.MAX_FIELDS to "MAX_AUTOFILL_FIELDS",
            HostAutofill.MAX_FIELD_INTS to "MAX_FIELD_INTS",
        ),
    )

    /** Rust numbers each hint in `hint_number`; the word at that number is the hint's own. */
    @Test
    fun autofillHintsEqualTheirRustNumbers() {
        val body = hostAutofill.text.substringAfter("pub const fn hint_number(", "")
            .substringBefore("\n}\n")
        val numbers = Regex("""AutofillHint::(\w+) => (\d+),""").findAll(body)
            .associate { it.groupValues[1] to it.groupValues[2].toInt() }
        val words = mapOf(
            "Username" to "username",
            "Password" to "password",
            "NewPassword" to "newPassword",
            "OneTimeCode" to "smsOTPCode",
            "Email" to "emailAddress",
            "Name" to "personName",
            "GivenName" to "personGivenName",
            "FamilyName" to "personFamilyName",
            "Phone" to "phoneNumber",
            "StreetAddress" to "streetAddress",
            "City" to "addressLocality",
            "PostalCode" to "postalCode",
            "Country" to "addressCountry",
        )
        assertEquals(words.keys, numbers.keys)
        assertEquals(HostAutofill.HINTS.size, words.size)
        for ((hint, word) in words) {
            assertEquals(hint, word, HostAutofill.HINTS[numbers.getValue(hint)])
        }
    }

    /** `MAX_PASTE_UNITS` is private to `Clipboard`; Rust's is `DEFAULT_MAX_LEN_BYTES / 2`. */
    @Test
    fun thePasteLimitEqualsItsRustTwin() = assertTwins(
        { rustConst(listOf(utf16, textEdit), it) },
        listOf(kotlinConst(kotlin("Clipboard.kt"), "MAX_PASTE_UNITS") to "MAX_TEXT_UNITS"),
    )

    /** `SENSITIVE_CLEAR_MS` is internal to `Clipboard`; Rust's is core's public `u32` constant. */
    @Test
    fun theSensitiveClipboardTimeEqualsItsRustTwin() = assertTwins(
        { rustConst(coreTextInput, it) },
        listOf(kotlinConst(kotlin("Clipboard.kt"), "SENSITIVE_CLEAR_MS") to "SENSITIVE_CLIP_MS"),
    )

    /**
     * `nativeEditorInfo`'s array: `Host::editor_info` writes `[i32; N]` in the order of its
     * `Some([…])`, and `HostView` reads each `EditorInfo` field from that slot, from arrays of
     * length N.
     */
    @Test
    fun theEditorInfoSlotsEqualTheirRustWrites() {
        val body = host.text.substringAfter("pub fn editor_info(&self) -> Option<[i32; ", "")
        check(body.isNotEmpty()) { "host/mod.rs has no `editor_info` of this shape" }
        val length = body.substringBefore("]>").trim().toInt()
        val written = body.substringAfter("Some([").substringBefore("])")
            .split(",").map { it.trim() }.filter { it.isNotEmpty() }
        assertEquals("the slots editor_info writes", length, written.size)
        val hostView = kotlin("HostView.kt")
        val view = hostView.text.lineSequence().map { it.trim() }.toList()
        // nativeEditorInfo refuses an array shorter than what it writes.
        val arrays = listOf(hostView to "info", hostView to "probe", activity to "editorInfo")
        for ((source, array) in arrays) {
            assertEquals(
                "${source.path}'s `$array` of length $length",
                1,
                countLines(source, "private val $array = IntArray($length)"),
            )
        }
        val pairs = listOf(
            "input_type" to "inputType",
            "ime_options" to "imeOptions",
            "offset(selection.start)" to "initialSelStart",
            "offset(selection.end)" to "initialSelEnd",
        )
        for ((rust, field) in pairs) {
            val slot = written.indexOf(rust)
            check(slot >= 0) { "editor_info no longer writes `$rust`" }
            assertEquals(
                "HostView.kt reads $field from slot $slot",
                1,
                view.count { it == "outAttrs.$field = info[$slot]" },
            )
        }
    }

    /** `HostActivity.kt`, for its `editorInfo` array. */
    private val activity = kotlin("HostActivity.kt")

    /** The plugin queue's two bounds and their Rust twins in `plugin_native/mod.rs`. */
    @Test
    fun thePluginQueueBoundsEqualTheirRustTwins() = assertTwins(
        { rustConst(pluginNative, it) },
        listOf(MAX_QUEUED_CALLS to "MAX_QUEUED", MAX_QUEUED_BYTES to "MAX_QUEUED_BYTES"),
    )

    /** The slots of `nativeCreate`'s info array and their Rust twins in `host/values.rs`. */
    @Test
    fun theInfoSlotsEqualTheirRustTwins() = assertTwins(
        { rustConst(hostValues, it) },
        listOf(
            HostValues.INFO_FILES to "INFO_FILES",
            HostValues.INFO_CACHE to "INFO_CACHE",
            HostValues.INFO_NO_BACKUP to "INFO_NO_BACKUP",
            HostValues.INFO_APP_VERSION to "INFO_APP_VERSION",
            HostValues.INFO_OS_VERSION to "INFO_OS_VERSION",
            HostValues.INFO_MAKER to "INFO_MAKER",
            HostValues.INFO_MODEL to "INFO_MODEL",
            HostValues.INFO_LENGTH to "INFO_LENGTH",
        ),
    )
}
