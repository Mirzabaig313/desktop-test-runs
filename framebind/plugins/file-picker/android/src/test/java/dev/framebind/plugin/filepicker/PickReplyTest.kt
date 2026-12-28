package dev.framebind.plugin.filepicker

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class PickReplyTest {
    private val allocated = ArrayList<ByteArray>()
    private val record: (Int) -> ByteArray = { size -> ByteArray(size).also { allocated += it } }

    @Test
    fun aFailedPrefixWriteLeavesTheArrayZeroFilled() {
        // Such a type never passes [FileTypes.fileType]. Written anyway, the prefix write throws
        // after the name is in the array.
        assertThrows(IllegalArgumentException::class.java) {
            PickReply("secret.txt", "text/\u0100", -1, 1_024, record)
        }
        assertTrue(isZeroFilled(allocated.single()))
    }
}
