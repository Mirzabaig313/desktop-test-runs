package dev.framebind.plugin.https

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Reads every source file of the module's `src/main` and checks that none logs: the plugin
 * carries URLs, tokens and bodies, and Kotlin never logs (rule 7). The check is `:host`'s
 * [MainSources]: comments are stripped, and nothing else, so a call after a URL literal on the
 * same line is seen. The build file declares `src/main` as an input of the test task, so an edit
 * of a source runs this test again.
 */
class NoLoggingSourceTest {
    @Test
    fun noLoggingCallInTheSources() {
        val files = MainSources.files()
        assertTrue("found ${files.size} sources", files.size >= 5)
        assertEquals(emptyList<String>(), MainSources.loggingCalls(files))
    }

    @Test
    fun aCallAfterAUrlLiteralIsSeen() {
        val pattern = "\\bprintln\\s*\\("
        val loggingIn = MainSources::loggingIn
        assertEquals(listOf(pattern), loggingIn("val u = \"https://a.example/\"; println(u)"))
        assertEquals(listOf(pattern), loggingIn("val c = '/'; val d = '/'; println(c)"))
        assertEquals(listOf(pattern), loggingIn("val r = \"\"\"a//b\"\"\"; println(r)"))
        assertEquals(listOf(pattern), loggingIn("val e = \"a\\\"//\"; println(e)"))
    }

    @Test
    fun aCallInsideACommentIsNotCode() {
        val loggingIn = MainSources::loggingIn
        assertEquals(emptyList<String>(), loggingIn("val a = 1 // println(a)"))
        assertEquals(emptyList<String>(), loggingIn("/* println(a)\n */ val a = 1"))
        assertEquals(emptyList<String>(), loggingIn("/** KDoc: println(a). */"))
    }
}
