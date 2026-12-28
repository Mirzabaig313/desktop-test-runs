package dev.framebind.lab.energy

import android.app.UiAutomation
import android.os.ParcelFileDescriptor
import java.io.ByteArrayOutputStream
import java.io.InputStream

/**
 * Runs commands as the shell user. `executeShellCommand` starts no shell, so scripts go to the
 * stdin of `sh` ([run]); [runPlain] is for commands that must not.
 */
internal class ProbeShell(private val automationSource: () -> UiAutomation) {

    /** Read at every call, as the connection can be swapped. */
    private val automation: UiAutomation get() = automationSource()

    /**
     * Runs [script] in one `sh` and returns its stdout, at most [MAX_OUTPUT_BYTES]. The `{ ... }`
     * group makes the shell parse it all before a command can read stdin.
     */
    fun run(script: String): String {
        val pipes = automation.executeShellCommandRw("sh")
        ParcelFileDescriptor.AutoCloseOutputStream(pipes[STDIN]).use { stdin ->
            stdin.write("{\nexec </dev/null\n$script\n}\n".toByteArray(Charsets.UTF_8))
        }
        return ParcelFileDescriptor.AutoCloseInputStream(pipes[STDOUT]).use(::readBounded)
    }

    /** Without a shell. */
    fun runPlain(command: String): String =
        ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(command))
            .use(::readBounded)

    fun writeText(outputDir: String, name: String, text: String) {
        run("mkdir -p $outputDir\ncat > $outputDir/$name <<'PROBE_TEXT_END'\n$text\nPROBE_TEXT_END")
    }

    private fun readBounded(stream: InputStream): String {
        val kept = ByteArrayOutputStream()
        val buffer = ByteArray(READ_CHUNK_BYTES)
        while (true) {
            val read = stream.read(buffer)
            if (read < 0) break
            // Keep reading so the command is not blocked on a full pipe.
            val room = MAX_OUTPUT_BYTES - kept.size()
            if (room > 0) kept.write(buffer, 0, minOf(read, room))
        }
        return kept.toString(Charsets.UTF_8.name())
    }

    private companion object {
        const val STDOUT = 0

        const val STDIN = 1

        const val READ_CHUNK_BYTES = 4096

        const val MAX_OUTPUT_BYTES = 16 * 1024
    }
}
