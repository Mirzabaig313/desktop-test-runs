package dev.framebind.lab.energy

import android.content.Context

internal class ProbeAssets(private val context: Context) {

    fun read(name: String): String =
        context.assets.open(name).use { it.readBytes().toString(Charsets.UTF_8) }

    /** [vars] are the probe's own fixed words, never device text. */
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
        /** Honors `FRAMEBIND_PROBE_DIR`. */
        const val PRELUDE_ASSET = "probe-0-prelude.sh"
    }
}
