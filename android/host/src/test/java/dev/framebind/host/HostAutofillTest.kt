package dev.framebind.host

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What Android's autofill is told, over a fake Android and a fake Rust, and, read in the sources,
 * the calls that must never be there: a value for a field, a save, a log line. The calls on the
 * Android classes themselves run on a phone only.
 */
class HostAutofillTest {
    /** Records each call as a word. */
    private class FakePlatform : AutofillPlatform {
        val calls = mutableListOf<String>()

        override fun setImportant(important: Boolean) {
            calls += "important $important"
        }

        override fun entered(field: AutofillField) {
            calls += "entered ${field.id}"
        }

        override fun exited(id: Int) {
            calls += "exited $id"
        }

        override fun cancel() {
            calls += "cancel"
        }

        fun take(): List<String> = calls.toList().also { calls.clear() }
    }

    /** Gives [fields] as Rust's numbers and keeps what it is asked to fill. */
    private class FakeFields(var fields: List<IntArray>) : AutofillFields {
        var reads = 0
        val filled = mutableListOf<Pair<Int, String>>()

        override fun read(out: IntArray): Int {
            reads++
            fields.forEachIndexed { i, field -> field.copyInto(out, i * field.size) }
            return fields.size
        }

        override fun fill(id: Int, text: String): Boolean {
            filled += id to text
            return id == USER
        }
    }

    private val user = intArrayOf(USER, 0, 0x21, 10, 20, 300, 40, 1)
    private val password = intArrayOf(PASSWORD, 1, 0x81, 0, 70, 1080, 40, 0)
    private val platform = FakePlatform()
    private val rust = FakeFields(listOf(user, password))
    private val autofill = HostAutofill(platform, rust)

    /** Before the first hinted field Android gets an empty structure, and Rust is not asked. */
    @Test
    fun nothingIsGivenBeforeAFieldIsEntered() {
        assertEquals(emptyList<AutofillField>(), autofill.fields())
        assertFalse(autofill.shows(USER))
        autofill.exit(USER)
        autofill.end()
        assertEquals(emptyList<String>(), platform.take())
        assertEquals(0, rust.reads)
    }

    @Test
    fun theViewCountsBeforeTheFieldIsEntered() {
        autofill.enter(USER)
        assertEquals(listOf("important true", "entered $USER"), platform.take())
        autofill.exit(USER)
        autofill.enter(PASSWORD)
        assertEquals(listOf("exited $USER", "entered $PASSWORD"), platform.take())
    }

    @Test
    fun theFieldsCarryRustsNumbers() {
        autofill.enter(USER)
        val want = listOf(
            AutofillField(USER, "username", 0x21, 10, 20, 300, 40, true),
            AutofillField(PASSWORD, "password", 0x81, 0, 70, 1080, 40, false),
        )
        assertEquals(want, autofill.fields())
    }

    /** The form gone: a cancel, the view no longer counts, and the structure is empty again. */
    @Test
    fun theEndCancelsOnce() {
        autofill.enter(USER)
        platform.take()
        autofill.end()
        autofill.end()
        assertEquals(listOf("cancel", "important false"), platform.take())
        assertEquals(emptyList<AutofillField>(), autofill.fields())
    }

    @Test
    fun onlyAListedFieldShows() {
        autofill.enter(USER)
        assertTrue(autofill.shows(PASSWORD))
        assertFalse(autofill.shows(99))
        rust.fields = emptyList()
        assertFalse(autofill.shows(PASSWORD))
    }

    /** A field gone between Rust's request and this call is not entered. */
    @Test
    fun aFieldThatHasGoneIsNotEntered() {
        autofill.enter(99)
        assertEquals(listOf("important true"), platform.take())
        autofill.end()
        assertEquals(listOf("cancel", "important false"), platform.take())
    }

    @Test
    fun aHintWithNoWordIsLeftOut() {
        rust.fields = listOf(user, password.copyOf().also { it[HostAutofill.FIELD_HINT] = 13 })
        autofill.enter(USER)
        assertEquals(listOf(USER), autofill.fields().map { it.id })
    }

    @Test
    fun aFillGoesToRustAsItCame() {
        autofill.enter(USER)
        val ann = FilledValue(USER, true) { "ann" }
        val hunter = FilledValue(PASSWORD, true) { StringBuilder("hunter2") }
        assertTrue(autofill.fill(2) { listOf(ann, hunter)[it] })
        assertEquals(listOf(USER to "ann", PASSWORD to "hunter2"), rust.filled)
        assertFalse(autofill.fill(1) { hunter })
    }

    /** Android throws when a value that is no text is asked for its text, so it never is. */
    @Test
    fun aValueThatIsNoTextIsPassedOver() {
        autofill.enter(USER)
        val switch = FilledValue(PASSWORD, false) { error("asked for its text") }
        val ann = FilledValue(USER, true) { "ann" }
        assertTrue(autofill.fill(3) { listOf(switch, null, ann)[it] })
        assertEquals(listOf(USER to "ann"), rust.filled)
        assertFalse(autofill.fill(2) { listOf(switch, null)[it] })
    }

    /** The adapter looks for a missing value before it reads one. */
    @Test
    fun aMissingValueIsNotRead() {
        val body = source("HostAutofill.kt").substringAfter("fun valueAt(values:", "")
        val checked = body.indexOf("if (value == null) return null")
        assertTrue("checked first", checked in 0 until body.indexOf("value.isText"))
    }

    private fun source(name: String) = MainSources.stripComments(
        RepositoryFile("android/host/src/main/java/dev/framebind/host/$name").text,
    )

    /**
     * No child of the structure has a value, a text or a placeholder. Every use of the child
     * counts, a property set with `=` and a use that is no call among them, and so does every use
     * of the structure and every child made anywhere else.
     */
    @Test
    fun theStructureHoldsNoText() {
        val body = source("HostAutofill.kt").substringAfter("fun describe(", "")
            .substringBefore("\n        }\n")
        fun uses(name: String) = Regex("""\b$name\b(?:\s*\??\.\s*(\w+\(?))?""").findAll(body)
            .map { it.groupValues[1] }.toList()
        val allowed = listOf(
            "", // `val child =`
            "setAutofillId(", "setAutofillType(", "setAutofillHints(", "setInputType(",
            "setDimens(", "setEnabled(", "setFocusable(", "setFocused(", "setDataIsSensitive(",
        )
        assertEquals(allowed, uses("child"))
        // The parameter, then its three uses.
        assertEquals(listOf("", "autofillId", "addChildCount(", "newChild("), uses("structure"))
        val made = listOf("HostAutofill.kt", "HostView.kt", "HostActivity.kt")
            .sumOf { Regex("""\b(newChild|asyncNewChild)\b""").findAll(source(it)).count() }
        assertEquals("children made", 1, made)
    }

    /** Nothing reports a value, saves a session, or hands autofill the accessibility nodes. */
    @Test
    fun noSourceSavesOrReportsAValue() {
        val forbidden = listOf(
            Regex("""\bcommit\s*\("""),
            Regex("""notifyValueChanged"""),
            Regex("""setAutofillValue|AutofillValue\.for"""),
            Regex("""super\s*\.\s*(autofill|onProvideAutofillVirtualStructure|isVisibleTo)"""),
        )
        for (name in listOf("HostAutofill.kt", "HostView.kt", "HostActivity.kt")) {
            val code = source(name)
            for (call in forbidden) assertFalse("$name: $call", call.containsMatchIn(code))
            assertEquals(name, emptyList<String>(), MainSources.loggingIn(code))
        }
    }

    /** By the known key alone, by the class alone, and nothing else of the state. */
    @Test
    fun filledTextsAreKnownByKeyAndByClass() {
        val map = "android.view.autofill.ParcelableMap"
        assertTrue(SavedAutofill.holdsTexts("android:lastAutoFilledData", "some.other.Map"))
        assertTrue(SavedAutofill.holdsTexts("android:lastAutoFilledData", null))
        assertTrue(SavedAutofill.holdsTexts("android:renamed", map))
        assertFalse(SavedAutofill.holdsTexts("android:renamed", null))
        assertFalse(SavedAutofill.holdsTexts("android:sessionId", "java.lang.Integer"))
        assertFalse(SavedAutofill.holdsTexts("android:viewHierarchyState", "android.os.Bundle"))
    }

    /** The texts Android filled leave the saved state after `super` has put them there. */
    @Test
    fun theSavedStateLosesTheFilledTexts() {
        val body = source("HostActivity.kt")
            .substringAfter("override fun onSaveInstanceState(", "").substringBefore("\n    }\n")
        val saved = body.indexOf("super.onSaveInstanceState(outState)")
        val removed = body.indexOf("SavedAutofill.remove(outState)")
        assertTrue("removed after super", saved in 0 until removed)
    }

    /** The session ends before `super`, which would save it when the activity finishes. */
    @Test
    fun theSessionEndsBeforeTheActivity() {
        val body = source("HostActivity.kt")
            .substringAfter("override fun onDestroy(", "").substringBefore("\n    }\n")
        val ended = body.indexOf("hostAutofill?.end()")
        val destroyed = body.indexOf("super.onDestroy()")
        assertTrue("ended before super", ended in 0 until destroyed)
    }

    private companion object {
        const val USER = 7
        const val PASSWORD = 8
    }
}
