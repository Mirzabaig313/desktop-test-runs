package dev.framebind.lab.energy

import android.content.Context

/** Reads the probes' shell scripts from the test APK's assets. */
internal class ProbeAssets(private val context: Context) {

    /** The text of the asset [name]. */
    fun read(name: String): String =
        context.assets.open(name).use { it.readBytes().toString(Charsets.UTF_8) }

    /**
     * A script to hand to [ProbeShell]: the shell variables in [vars] (the probe's own fixed
     * words, never device text), the folder the files go to, the shared prelude, then the
     * scripts [names] in order.
     */
    fun script(
        outputDir: String,
        vararg names: String,
        vars: Map<String, String> = emptyMap(),
    ): String = buildString {
        vars.forEach { (name, value) -> append(name).append("='").append(value).append("'\n") }
        append("FRAMEBIND_PROBE_DIR=").append(outputDir).append('\n')
        append(read(PRELUDE_ASSET)).append('\n')
        names.forEach { append(read(it)).append('\n') }
    }

    companion object {
        /** The helpers every script uses; it honours `FRAMEBIND_PROBE_DIR`. */
        const val PRELUDE_ASSET = "probe-0-prelude.sh"
    }
}
