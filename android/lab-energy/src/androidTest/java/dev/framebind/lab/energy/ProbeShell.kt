package dev.framebind.lab.energy

import android.app.UiAutomation
import android.os.ParcelFileDescriptor
import java.io.ByteArrayOutputStream
import java.io.InputStream

/**
 * Runs shell commands with the shell user's rights, through [UiAutomation].
 *
 * `executeShellCommand` splits its string at spaces and starts no shell, so quotes and
 * redirection do not work in it. A script written to the stdin of one `sh` does, which is why
 * [run] uses the read-write form (API 31). [runPlain] is the plain form, for a command that must
 * not go through `sh`.
 */
internal class ProbeShell(private val automationSource: () -> UiAutomation) {

    /** The connection to use now: probe 3 swaps it, so it is read at every call. */
    private val automation: UiAutomation get() = automationSource()

    /**
     * Runs [script] in one `sh` and returns what it wrote to stdout, at most [MAX_OUTPUT_BYTES]
     * of it. The script is wrapped in a `{ ... }` group, so the shell has parsed all of it before
     * a command in it could read the rest from stdin, and its stdin is then /dev/null (a here
     * document in the script still feeds a command). Runs on the instrumentation thread and
     * blocks until the script ends.
     */
    fun run(script: String): String {
        val pipes = automation.executeShellCommandRw("sh")
        ParcelFileDescriptor.AutoCloseOutputStream(pipes[STDIN]).use { stdin ->
            stdin.write("{\nexec </dev/null\n$script\n}\n".toByteArray(Charsets.UTF_8))
        }
        return ParcelFileDescriptor.AutoCloseInputStream(pipes[STDOUT]).use(::readBounded)
    }

    /**
     * Runs [command] with `executeShellCommand`: split at spaces, no shell, no redirection.
     * Returns what it wrote to stdout, at most [MAX_OUTPUT_BYTES]. Blocks until it ends.
     */
    fun runPlain(command: String): String =
        ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(command))
            .use(::readBounded)

    /** Writes [text] to the file [name] in the probe's output folder, through a here document. */
    fun writeText(outputDir: String, name: String, text: String) {
        run("mkdir -p $outputDir\ncat > $outputDir/$name <<'PROBE_TEXT_END'\n$text\nPROBE_TEXT_END")
    }

    private fun readBounded(stream: InputStream): String {
        val kept = ByteArrayOutputStream()
        val buffer = ByteArray(READ_CHUNK_BYTES)
        while (true) {
            val read = stream.read(buffer)
            if (read < 0) break
            // Keep reading after the cap so the command is not blocked on a full pipe.
            val room = MAX_OUTPUT_BYTES - kept.size()
            if (room > 0) kept.write(buffer, 0, minOf(read, room))
        }
        return kept.toString(Charsets.UTF_8.name())
    }

    private companion object {
        /** Index of the shell's stdout in the array `executeShellCommandRw` returns. */
        const val STDOUT = 0

        /** Index of the shell's stdin in the same array. */
        const val STDIN = 1

        const val READ_CHUNK_BYTES = 4096

        /** The steps print a few short lines; a command that prints more is cut here. */
        const val MAX_OUTPUT_BYTES = 16 * 1024
    }
}
