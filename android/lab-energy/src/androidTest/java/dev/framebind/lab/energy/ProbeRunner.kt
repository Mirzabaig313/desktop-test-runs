package dev.framebind.lab.energy

import android.app.Instrumentation
import android.os.Bundle
import android.util.Log

/** [label] starts its log lines and [testName] is what Test Lab shows. */
internal class ProbeCase(val label: String, val testName: String, val body: () -> String)

/**
 * Runs each step as a test case in `am instrument -r` format. A step the device refuses is a
 * finding, so every step passes and records `threw=1`. Only `word=number` lines are logged, so no
 * device or user text reaches the log.
 */
internal class ProbeRunner(private val instrumentation: Instrumentation) {

    fun run(cases: List<ProbeCase>, cleanup: () -> String) {
        try {
            cases.forEachIndexed { index, case -> runCase(case, index + 1, cases.size) }
        } finally {
            runCleanup(cleanup)
        }
    }

    fun resultBundle(caseCount: Int) = Bundle().apply {
        val summary = "\nTime: 0\n\nOK ($caseCount tests)\n\n"
        putString(Instrumentation.REPORT_KEY_STREAMRESULT, summary)
    }

    private fun runCase(case: ProbeCase, number: Int, total: Int) {
        val started = statusBundle(case, number, total, "\n$TEST_CLASS:")
        instrumentation.sendStatus(STATUS_START, started)
        try {
            logLines(case.label, case.body())
        } catch (_: Exception) {
            Log.i(TAG, "step=${case.label} threw=1")
        }
        instrumentation.sendStatus(STATUS_OK, statusBundle(case, number, total, "."))
    }

    private fun runCleanup(cleanup: () -> String) {
        try {
            logLines("cleanup", cleanup())
        } catch (_: Exception) {
            Log.i(TAG, "step=cleanup threw=1")
        }
    }

    private fun logLines(label: String, output: String) {
        var dropped = 0
        for (line in output.lineSequence().filter { it.isNotEmpty() }) {
            if (PAIRS_ONLY.matches(line)) Log.i(TAG, "step=$label $line") else dropped++
        }
        if (dropped > 0) Log.i(TAG, "step=$label dropped_lines=$dropped")
    }

    private fun statusBundle(case: ProbeCase, number: Int, total: Int, stream: String) =
        Bundle().apply {
            putString(Instrumentation.REPORT_KEY_IDENTIFIER, RUNNER_ID)
            putString("class", TEST_CLASS)
            putString("test", case.testName)
            putInt("numtests", total)
            putInt("current", number)
            putString(Instrumentation.REPORT_KEY_STREAMRESULT, stream)
        }

    private companion object {
        const val TAG = "FramebindLabEnergy"
        const val RUNNER_ID = "FramebindLabEnergy"
        const val TEST_CLASS = "dev.framebind.lab.energy.EnergyProbe"

        const val STATUS_START = 1
        const val STATUS_OK = 0

        val PAIRS_ONLY = Regex("[a-z0-9_]+=[0-9]+( [a-z0-9_]+=[0-9]+)*")
    }
}
