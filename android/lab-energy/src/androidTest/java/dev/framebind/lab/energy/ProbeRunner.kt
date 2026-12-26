package dev.framebind.lab.energy

import android.app.Instrumentation
import android.os.Bundle
import android.util.Log

/**
 * One step of a probe: [label] is the fixed word its log lines start with, [testName] the name
 * Test Lab shows for it, and [body] runs the step and returns the lines it wants logged.
 */
internal class ProbeCase(val label: String, val testName: String, val body: () -> String)

/**
 * Runs the steps of a probe one after the other and reports each as a test case in the status
 * format `am instrument -r` prints, which is what Test Lab reads.
 *
 * A step the device refuses is a finding, not a failure: every exception from a step is recorded
 * (`threw=1`) and the next step runs, and every step reports a pass. This lab module logs under
 * a fixed tag, and only lines that are `word=number` pairs, so no text from the device or a user
 * reaches the log.
 */
internal class ProbeRunner(private val instrumentation: Instrumentation) {

    /** Runs [cases], then [cleanup] (also after a case threw); blocks for the whole probe. */
    fun run(cases: List<ProbeCase>, cleanup: () -> String) {
        try {
            cases.forEachIndexed { index, case -> runCase(case, index + 1, cases.size) }
        } finally {
            runCleanup(cleanup)
        }
    }

    /** The result bundle to hand to `Instrumentation.finish` after [run]. */
    fun resultBundle(caseCount: Int) = Bundle().apply {
        val summary = "\nTime: 0\n\nOK ($caseCount tests)\n\n"
        putString(Instrumentation.REPORT_KEY_STREAMRESULT, summary)
    }

    private fun runCase(case: ProbeCase, number: Int, total: Int) {
        val started = statusBundle(case, number, total, "\n$TEST_CLASS:")
        instrumentation.sendStatus(STATUS_START, started)
        // Errors (VirtualMachineError) are not caught.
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

    /** Logs the lines of a step's output that are only `word=number` pairs; counts the rest. */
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

        /** The `am instrument -r` status codes for a test that starts and one that passes. */
        const val STATUS_START = 1
        const val STATUS_OK = 0

        /** A step's output line that may be logged: one or more `word=number` pairs. */
        val PAIRS_ONLY = Regex("[a-z0-9_]+=[0-9]+( [a-z0-9_]+=[0-9]+)*")
    }
}
