package dev.framebind.plugin.securestore

import java.io.File
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.nio.file.StandardOpenOption
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * The lock between two processes of an app, with a second JVM as the other process: a lock file
 * says nothing between two threads of one.
 */
class TwoProcessesTest {
    @get:Rule val temporary = TemporaryFolder()

    /** A JVM that runs [OtherProcess] over [folder]. */
    private fun otherProcess(folder: File, order: String): Process {
        val classes = listOf(
            OtherProcess::class.java, BlobFiles::class.java, Unit::class.java,
        ).map { File(it.protectionDomain.codeSource.location.toURI()).path }
        val java = File(System.getProperty("java.home"), "bin/java").path
        val classPath = classes.distinct().joinToString(File.pathSeparator)
        return ProcessBuilder(
            java, "-cp", classPath, OtherProcess::class.java.name, folder.path, order,
        ).redirectError(ProcessBuilder.Redirect.INHERIT).start()
    }

    @Test
    fun aPutWaitsForTheOtherProcess() {
        val other = otherProcess(temporary.root, "hold")
        val said = other.inputStream.bufferedReader()
        assertEquals("held", said.readLine())
        val lockFile = File(temporary.root, "${BlobFiles.FOLDER}/${BlobFiles.LOCK_FILE}").toPath()
        FileChannel.open(lockFile, StandardOpenOption.WRITE).use {
            assertNull("the other process has it", it.tryLock())
        }
        val system = FakeSystem(temporary.root)
        val marker = File(temporary.root, OtherProcess.MARKER)
        val seen = AtomicReference<Boolean?>()
        val begins = CountDownLatch(1)
        val waiting = thread(isDaemon = true) {
            val files = BlobFiles({ system.parent }, FileDisk)
            begins.countDown()
            files.open(makesFolder = true).use { seen.set(marker.exists()) }
        }
        assertTrue(begins.await(HANG_S, TimeUnit.SECONDS))
        // Only now does the other process write its mark and end.
        other.outputStream.use { it.write('\n'.code) }
        waiting.join(TimeUnit.SECONDS.toMillis(HANG_S))
        assertTrue(other.waitFor(HANG_S, TimeUnit.SECONDS))
        assertEquals("the lock came after the other let go", true, seen.get())
    }

    /** The system frees the lock of a process that died. */
    @Test
    fun aDeadProcessLeavesNoLock() {
        val other = otherProcess(temporary.root, "die")
        assertTrue(other.waitFor(HANG_S, TimeUnit.SECONDS))
        assertEquals(OtherProcess.DIED, other.exitValue())
        val folder = File(temporary.root, BlobFiles.FOLDER)
        assertEquals(setOf(".lock", "token.blob.tmp"), folder.list()?.toSet())
        val plugin = FakeSystem(temporary.root).plugin()
        assertEquals(DONE, plugin.ask(put("token", byteArrayOf(1))))
        assertEquals(setOf(".lock", "token.blob"), folder.list()?.toSet())
    }
}

/** The other process of the app. */
internal object OtherProcess {
    const val MARKER = "marker"
    const val DIED = 9

    @JvmStatic
    fun main(arguments: Array<String>) {
        val parent = File(arguments[0])
        BlobFiles({ parent }, FileDisk).open(makesFolder = true).use { blobs ->
            if (arguments[1] == "die") {
                blobs.write("token", byteArrayOf(1, 1)) { Runtime.getRuntime().halt(DIED); true }
            }
            println("held")
            System.`in`.read()
            Files.createFile(File(parent, MARKER).toPath())
        }
    }
}
