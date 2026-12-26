package dev.framebind.host.plugin

import dev.framebind.host.RepositoryFile
import java.lang.reflect.Modifier
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The constants of [PermissionState] against `plugins/permission-states.txt`, the list the Rust
 * test of `framebind_core::plugin::PermissionState` reads too: every name in the list is a
 * constant of that name and code, and no constant is missing from the list.
 */
class PermissionStatesTest {
    /** The list's `NAME = code` lines, read as strictly as the Rust test reads them. */
    private fun sharedList(): Map<String, Int> {
        val states = LinkedHashMap<String, Int>()
        val text = RepositoryFile("plugins/permission-states.txt").text
        for (line in text.lines()) {
            if (line.isBlank() || line.startsWith("#")) continue
            val parts = line.split(" = ")
            assertEquals("not a `NAME = code` line: $line", 2, parts.size)
            val (name, number) = parts
            val code = number.toIntOrNull()
            assertTrue("not a code from 1 to 255: $line", code != null && code in 1..255)
            assertFalse("$name is listed twice", name in states)
            assertFalse("the code $code is listed twice", code in states.values)
            states[name] = code!!
        }
        return states
    }

    /** The `const val` Int fields of [PermissionState], by name. */
    private fun constants(): Map<String, Int> =
        PermissionState::class.java.declaredFields
            .filter { Modifier.isStatic(it.modifiers) && it.type == Int::class.javaPrimitiveType }
            .associate { it.name to it.getInt(null) }

    @Test
    fun theConstantsAreTheSharedList() {
        val listed = sharedList()
        assertEquals(4, listed.size)
        assertEquals(listed, constants())
    }
}
