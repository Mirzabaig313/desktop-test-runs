package dev.framebind.lab.energy

/**
 * Probe 1: each step is a shell script in the test APK's assets, run through [ProbeShell]. Its
 * outputs go to `/sdcard/Download/framebind-probe/`.
 */
internal class ProbeOne(private val shell: ProbeShell, private val assets: ProbeAssets) {

    /** The steps in the order the probe runs them. */
    fun cases(): List<ProbeCase> = STEPS.map { step ->
        ProbeCase(step.label, step.testName) { shell.run(assets.script(OUTPUT_DIR, step.asset)) }
    }

    /** Runs after the steps, also after one threw: stops the gallery, clears the property. */
    fun cleanup(): String = shell.run(assets.script(OUTPUT_DIR, CLEANUP_ASSET))

    private class Step(val label: String, val testName: String, val asset: String)

    private companion object {
        const val OUTPUT_DIR = "/sdcard/Download/framebind-probe"
        const val CLEANUP_ASSET = "probe-cleanup.sh"

        val STEPS = listOf(
            Step("1", "dumpsysList", "probe-1-dumpsys-list.sh"),
            Step("2", "powerStatsDump", "probe-2-power-stats.sh"),
            Step("3", "labProperty", "probe-3-lab-property.sh"),
            Step("4a", "galleryS6AtRest", "probe-4a-gallery-s6-at-rest.sh"),
            Step("4b", "galleryListFlings", "probe-4b-gallery-list-flings.sh"),
            Step("5", "deviceFacts", "probe-5-device-facts.sh"),
        )
    }
}
