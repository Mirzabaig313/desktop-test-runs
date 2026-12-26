package dev.framebind.host.plugin

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * [MainSources]' scan of code text, the check every plugin module's no-logging test runs on its
 * own `src/main`: comments are stripped, and nothing else, so a call after a literal that holds
 * `//` on the same line is seen.
 */
class MainSourcesTest {
    private val println = "\\bprintln\\s*\\("

    @Test
    fun aCallAfterALiteralIsSeen() {
        val loggingIn = MainSources::loggingIn
        assertEquals(listOf(println), loggingIn("val u = \"a://b\"; println(u)"))
        assertEquals(listOf(println), loggingIn("val u = \"https://a.example/\"; println(u)"))
        assertEquals(listOf(println), loggingIn("val c = '/'; val d = '/'; println(c)"))
        assertEquals(listOf(println), loggingIn("val r = \"\"\"a//b\"\"\"; println(r)"))
        assertEquals(listOf(println), loggingIn("val e = \"a\\\"//\"; println(e)"))
        assertEquals(listOf("\\bLog\\.[a-z]+\\("), loggingIn("Log.d(\"x\", \"y\")"))
    }

    @Test
    fun aCallInsideACommentIsNotCode() {
        val loggingIn = MainSources::loggingIn
        assertEquals(emptyList<String>(), loggingIn("val a = 1 // println(a)"))
        assertEquals(emptyList<String>(), loggingIn("/* println(a)\n */ val a = 1"))
        assertEquals(emptyList<String>(), loggingIn("/** KDoc: println(a). */"))
    }

    @Test
    fun aLogCallWouldBeSeen() {
        val loggingIn = MainSources::loggingIn
        assertEquals(listOf("\\bLog\\.[a-z]+\\("), loggingIn("Log.w(\"picker\", name)"))
        assertEquals(listOf("printStackTrace"), loggingIn("e.printStackTrace()"))
    }
}
