package dev.framebind.lab.energy

import android.app.Instrumentation

/**
 * Probe 2: the routes probe 1 showed to work on a Test Lab Pixel (user build), where the shell
 * may not call the power-stats HAL and `am`, `cmd` and `input` fail. Its outputs go to
 * `/sdcard/Download/framebind-probe2/`.
 *
 * 1. GPU rails through a Perfetto trace (`android.power`, `collect_power_rails`).
 * 2. `dumpsys powerstats`, the framework service.
 * 3. The gallery started from the test (`Context.startActivity`) with the lab property set.
 * 4. Five flings injected from the test (`UiAutomation.injectInputEvent`).
 * 5. The restart between two arms: the lab app in front, `killBackgroundProcesses`, the
 *    property cleared, the gallery started again, and the plain `am force-stop` once.
 * 6. The property cleared and read back.
 */
internal class ProbeTwo(
    private val instrumentation: Instrumentation,
    private val shell: ProbeShell,
    private val assets: ProbeAssets,
) {
    private val appContext = instrumentation.targetContext
    private val control = GalleryControl(appContext)

    /** The steps in the order the probe runs them. */
    fun cases(): List<ProbeCase> = listOf(
        ProbeCase("p2s1", "perfettoRails", ::perfettoRails),
        ProbeCase("p2s2", "powerStatsService", ::powerStatsService),
        ProbeCase("p2s3", "startGalleryFromTest", ::startGalleryFromTest),
        ProbeCase("p2s4", "injectInputFromTest", ::injectInputFromTest),
        ProbeCase("p2s5", "restartBetweenArms", ::restartBetweenArms),
        ProbeCase("p2s6", "clearProperty", ::clearProperty),
    )

    /** Runs after the steps, also after one threw: clears the lab property. */
    fun cleanup(): String = setProperty("99a-cleanup-set.txt", "99b-cleanup-read.txt", "")

    private fun script(vararg names: String, vars: Map<String, String> = emptyMap()) =
        shell.run(assets.script(OUTPUT_DIR, *names, vars = vars))

    private fun perfettoRails(): String {
        val first = script("probe2-0-config.sh", "probe2-1-perfetto-rails.sh")
        if (!TRACE_MISSING.containsMatchIn(first)) return first
        // The stdin route left no trace: write the config to a file and run `perfetto -c <file>`
        // with the plain `executeShellCommand` (no shell, no stdin).
        val configFile = script("probe2-0-config.sh", "probe2-1b-perfetto-config-file.sh")
        val output = shell.runPlain(PERFETTO_PLAIN_COMMAND)
        shell.writeText(OUTPUT_DIR, "01d-perfetto-plain-output.txt", output)
        val copy = script("probe2-0-config.sh", "probe2-1c-perfetto-plain-copy.sh")
        return "$first\n$configFile\nplain_output_bytes=${output.length}\n$copy"
    }

    private fun powerStatsService() = script("probe2-2-powerstats-service.sh")

    private fun startGalleryFromTest(): String = buildString {
        appendLine(setProperty("03a-property-set.txt", "03b-property-read.txt", "open=s6"))
        appendLine(startActivityLine(GALLERY, GALLERY_ACTIVITY, "03e-gallery-start-error.txt"))
        Thread.sleep(SETTLE_AFTER_START_MS)
        appendLine(recordFocus("03c-focus-shell.txt", "03d-focus-accessibility.txt"))
    }

    private fun injectInputFromTest(): String = buildString {
        val metrics = appContext.resources.displayMetrics
        val input =
            ProbeInput({ instrumentation.uiAutomation }, metrics.widthPixels, metrics.heightPixels)
        appendLine("screen_w=${metrics.widthPixels} screen_h=${metrics.heightPixels}")
        var accepted = 0
        var total = 0
        repeat(FLING_COUNT) {
            val counts = input.flingUp()
            accepted += counts.accepted
            total += counts.total
            Thread.sleep(FLING_INTERVAL_MS)
        }
        appendLine("flings_sent=$FLING_COUNT events_accepted=$accepted events_total=$total")
        appendLine(recordFocus("04a-focus-shell.txt", "04b-focus-accessibility.txt"))
    }

    private fun restartBetweenArms(): String = buildString {
        appendLine(startActivityLine(LAB_APP, LAB_ACTIVITY, "05a-lab-start-error.txt"))
        Thread.sleep(SETTLE_AFTER_SWITCH_MS)
        appendLine(recordFocus("05b-focus-lab-shell.txt", "05c-focus-lab-accessibility.txt"))
        val killError = control.killBackground(GALLERY)
        shell.writeText(OUTPUT_DIR, "05d-kill-error.txt", killError ?: "none")
        appendLine("kill_threw=${if (killError == null) 0 else 1}")
        Thread.sleep(SETTLE_AFTER_SWITCH_MS)
        appendLine(pids("05e-pids-after-kill.txt"))
        appendLine(setProperty("05f-property-set.txt", "05g-property-read.txt", ""))
        appendLine(startActivityLine(GALLERY, GALLERY_ACTIVITY, "05h-gallery-start-error.txt"))
        Thread.sleep(SETTLE_AFTER_START_MS)
        appendLine(recordFocus("05i-focus-restart-shell.txt", "05j-focus-restart-a11y.txt"))
        appendLine(pids("05k-pids-after-restart.txt"))
        // The plain form, once: no `sh`, so it is the shell's own `am` that has to work.
        val forceStop = shell.runPlain("am force-stop $GALLERY")
        shell.writeText(OUTPUT_DIR, "05l-plain-force-stop-output.txt", forceStop)
        appendLine("plain_force_stop_output_bytes=${forceStop.length}")
        Thread.sleep(SETTLE_AFTER_SWITCH_MS)
        appendLine(pids("05m-pids-after-force-stop.txt"))
    }

    private fun clearProperty() = setProperty("06a-property-clear.txt", "06b-property-read.txt", "")

    private fun setProperty(setFile: String, readFile: String, value: String) = script(
        "probe2-property.sh",
        vars = mapOf("VALUE" to value, "SET_FILE" to setFile, "READ_FILE" to readFile),
    )

    private fun pids(file: String) = script("probe2-pids.sh", vars = mapOf("PIDS_FILE" to file))

    /** The focused window, from the shell's `dumpsys window` and from the accessibility root. */
    private fun recordFocus(shellFile: String, accessibilityFile: String): String {
        val shellLines = script("probe2-focus.sh", vars = mapOf("FOCUS_FILE" to shellFile))
        val root = instrumentation.uiAutomation.rootInActiveWindow?.packageName?.toString()
        shell.writeText(OUTPUT_DIR, accessibilityFile, root ?: "none")
        val present = if (root == null) 0 else 1
        val isGallery = if (root == GALLERY) 1 else 0
        return "$shellLines\naccessibility_root=$present accessibility_is_gallery=$isGallery"
    }

    private fun startActivityLine(
        packageName: String,
        className: String,
        errorFile: String,
    ): String {
        val error = control.startActivity(packageName, className)
        shell.writeText(OUTPUT_DIR, errorFile, error ?: "none")
        return "start_threw=${if (error == null) 0 else 1}"
    }

    private companion object {
        const val OUTPUT_DIR = "/sdcard/Download/framebind-probe2"
        const val GALLERY = "dev.framebind.gallery"
        const val GALLERY_ACTIVITY = "dev.framebind.gallery.MainActivity"
        const val LAB_APP = "dev.framebind.lab.energy"
        const val LAB_ACTIVITY = "dev.framebind.lab.energy.LabActivity"

        const val PERFETTO_PLAIN_COMMAND = "perfetto --txt -c /data/local/tmp/fb-rails.cfg " +
            "-o /data/misc/perfetto-traces/fb-rails-plain.perfetto-trace"

        /** The line `probe2-1-perfetto-rails.sh` prints when the trace copy is empty or absent. */
        val TRACE_MISSING = Regex("(?m)^trace_copied_bytes=0$")

        const val SETTLE_AFTER_START_MS = 5_000L
        const val SETTLE_AFTER_SWITCH_MS = 2_000L
        const val FLING_COUNT = 5
        const val FLING_INTERVAL_MS = 3_000L
    }
}
