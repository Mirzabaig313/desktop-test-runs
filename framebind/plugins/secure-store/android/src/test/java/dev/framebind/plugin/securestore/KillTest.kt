package dev.framebind.plugin.securestore

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * The process dies at each step of a put, a delete and a clear: that step and none after it is
 * made, but for a write, which leaves half a file. What a new process then finds is whole. A power
 * cut is not played: that the steps wait for the disk, in this order, is what a test can see of it.
 */
class KillTest {
    @get:Rule val temporary = TemporaryFolder()

    /** What a process left behind, and what the next one reads. */
    private class After(val token: Any, val leftovers: List<String>)

    /** Kills [request] at [step] of a store with `token` and `other`; null past its last step. */
    private fun killAt(step: Int, request: Request, isFirst: Boolean = false): After? {
        val system = FakeSystem(temporary.newFolder())
        val before = system.plugin()
        if (!isFirst) {
            before.ask(put("token", OLD))
            before.ask(put("other", OTHER))
        }
        system.steps.killAt(step)
        before.ask(request)
        val isKilled = system.steps.seen.size > step
        val leftovers = system.files().filter { it.endsWith(".tmp") }
        system.steps.reset()
        if (!isKilled) return null

        // A new process has the files and the Keystore, and nothing else.
        val next = FakeSystem(system.parent).also { it.keys.key = system.keys.key }.plugin()
        val token = next.ask(get("token"))
        val other = next.ask(get("other"))
        if (request.method == SecureStorePlugin.CLEAR) {
            assertTrue("step $step: $other", other == found(OTHER) || other == NOTHING)
        } else if (!isFirst) {
            assertEquals("step $step", found(OTHER), other)
        }
        val what = "step $step, what follows"
        assertEquals(what, DONE, next.ask(put("token", LAST)))
        assertEquals(what, found(LAST), next.ask(get("token")))
        assertEquals(what, emptyList<String>(), system.files().filter { it.endsWith(".tmp") })
        return After(token, leftovers)
    }

    private fun everyStep(request: Request, isFirst: Boolean = false): List<After> =
        generateSequence(0) { it + 1 }.map { killAt(it, request, isFirst) }
            .takeWhile { it != null }.filterNotNull().toList()

    private fun stepsOf(request: Request, isFirst: Boolean = false): List<String> {
        val system = FakeSystem(temporary.newFolder())
        val plugin = system.plugin()
        if (!isFirst) {
            plugin.ask(put("token", OLD))
            plugin.ask(put("other", OTHER))
        }
        system.steps.reset()
        plugin.ask(request)
        return system.steps.seen
    }

    @Test
    fun aPutThatDiesIsWholeOrAbsent() {
        val steps = stepsOf(put("token", NEW))
        val after = everyStep(put("token", NEW))
        assertEquals(steps.size, after.size)
        val create = steps.indexOf("create")
        val rename = steps.indexOf("rename")
        val end = listOf("create", "write", "keep", "rename", "syncFolder")
        assertEquals("each is kept before the next", end, steps.drop(create))
        for ((step, left) in after.withIndex()) {
            val expected = if (step <= rename) found(OLD) else found(NEW)
            assertEquals("${steps[step]} ($step)", expected, left.token)
            val isMade = step in create + 1..rename
            val temporary = if (isMade) listOf("token.blob.tmp") else emptyList()
            assertEquals("${steps[step]} ($step)", temporary, left.leftovers)
        }
    }

    @Test
    fun aFirstPutThatDiesIsWholeOrAbsent() {
        val steps = stepsOf(put("token", NEW), isFirst = true)
        assertTrue("make" in steps && "makeFolder" in steps)
        val rename = steps.indexOf("rename")
        for ((step, left) in everyStep(put("token", NEW), isFirst = true).withIndex()) {
            val expected = if (step <= rename) NOTHING else found(NEW)
            assertEquals("${steps[step]} ($step)", expected, left.token)
        }
    }

    @Test
    fun aDeleteThatDiesLeavesOneOrNone() {
        val steps = stepsOf(delete("token"))
        val gone = steps.indexOf("delete")
        for ((step, left) in everyStep(delete("token")).withIndex()) {
            val expected = if (step <= gone) found(OLD) else NOTHING
            assertEquals("${steps[step]} ($step)", expected, left.token)
        }
    }

    @Test
    fun aClearThatDiesNeverLosesTheKeyAlone() {
        val after = everyStep(clear())
        val steps = stepsOf(clear())
        assertEquals("the files are gone for good first", "syncFolder", steps[steps.size - 2])
        assertEquals("deleteKey", steps.last())
        assertEquals(steps.size, after.size)
        for (left in after) assertTrue("${left.token}", left.token in listOf(found(OLD), NOTHING))
    }

    /** The folder's own name is kept before the first secret in it is. */
    @Test
    fun aNewFolderIsKeptBeforeItsFiles() {
        val steps = stepsOf(put("token", NEW), isFirst = true)
        assertEquals(listOf("makeFolder", "syncFolder", "lock"), steps.take(3))
        assertEquals("once", 1, stepsOf(put("token", NEW)).count { it == "syncFolder" })
    }

    private companion object {
        val OLD = "the old secret".toByteArray()
        val NEW = "the new secret".toByteArray()
        val OTHER = "the other secret".toByteArray()
        val LAST = "the last secret".toByteArray()
    }
}
