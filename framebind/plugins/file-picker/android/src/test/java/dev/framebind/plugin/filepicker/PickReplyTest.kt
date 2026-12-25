package dev.framebind.plugin.filepicker

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The pick reply alone: its own wipe when writing its prefix fails. */
class PickReplyTest {
    private val allocated = ArrayList<ByteArray>()
    private val record: (Int) -> ByteArray = { size -> ByteArray(size).also { allocated += it } }

    @Test
    fun aFailedPrefixWriteLeavesTheArrayZeroFilled() {
        // A type of chars above one byte never passes FileTypes.fileType; written anyway, the
        // prefix write throws after the version, the result and the name are in the array.
        assertThrows(IllegalArgumentException::class.java) {
            PickReply("secret.txt", "text/\u0100", -1, 1_024, record)
        }
        assertTrue(isZeroFilled(allocated.single()))
    }
}
