package dev.framebind.plugin.securestore

import java.nio.channels.OverlappingFileLockException
import java.nio.file.FileAlreadyExistsException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** What the real file system calls do that the store's tests do not show. */
class FileDiskTest {
    @get:Rule val temporary = TemporaryFolder()

    /** How many files this JVM has open. By name: Android has no such class to compile against. */
    private fun openFiles(): Long {
        val system = Class.forName("java.lang.management.ManagementFactory")
            .getMethod("getOperatingSystemMXBean").invoke(null)
        return Class.forName("com.sun.management.UnixOperatingSystemMXBean")
            .getMethod("getOpenFileDescriptorCount").invoke(system) as Long
    }

    /** A second lock of one process is refused, and each refusal gives its file back. */
    @Test
    fun aRefusedLockLeavesNoFileOpen() {
        val file = temporary.root.toPath().resolve(BlobFiles.LOCK_FILE)
        FileDisk.lock(file).use {
            val before = openFiles()
            repeat(200) {
                assertThrows(OverlappingFileLockException::class.java) { FileDisk.lock(file) }
            }
            assertTrue("$before, then ${openFiles()}", openFiles() < before + 100)
        }
    }

    @Test
    fun aNewFileTakesNoOldOnesPlace() {
        val file = temporary.root.toPath().resolve("a")
        FileDisk.create(file).use {
            it.write(byteArrayOf(1, 2, 3))
            it.keep()
        }
        assertThrows(FileAlreadyExistsException::class.java) { FileDisk.create(file) }
        assertArrayEquals(byteArrayOf(1, 2, 3), FileDisk.read(file, 9))
        assertArrayEquals(byteArrayOf(1, 2), FileDisk.read(file, 2))
        FileDisk.syncFolder(temporary.root.toPath())
    }
}
