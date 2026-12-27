package dev.framebind.plugin.securestore

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle

/**
 * Runs the store over the real Keystore and the app's real folder, with no person and no test
 * library: `am instrument -w -e step <name>`, or every step of [StoreLab.IN_ONE_RUN] when none is
 * named, which is what Firebase Test Lab runs. The other steps belong to a row that
 * `scripts/lab-secure-store.sh` plays from outside: the app is stopped, installed again, or its
 * Keystore killed between two of them.
 *
 * It reports through the instrumentation's own bundles and logs nothing: for each step `ok`, or
 * the sentence of the check that failed, and the numbers it read. The secrets are made here.
 */
class StoreLabInstrumentation : Instrumentation() {
    private var names: List<String> = emptyList()
    private var seconds = 0

    /** Main thread. */
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        names = arguments?.getString("step")?.let(::listOf) ?: StoreLab.IN_ONE_RUN
        seconds = arguments?.getString("seconds")?.toIntOrNull() ?: DEFAULT_SECONDS
        start()
    }

    /** The instrumentation's own thread. */
    override fun onStart() {
        super.onStart()
        val lab = StoreLab(targetContext, seconds)
        val result = Bundle()
        var failed = 0
        for ((index, name) in names.withIndex()) {
            tell(START, name, index, "\n${javaClass.name}:")
            val said = try {
                "ok ${lab.run(name)}"
            } catch (e: LabFailure) {
                failed++
                "failed: ${e.message}"
            } catch (e: Exception) {
                // Its text can hold a path: the class says enough.
                failed++
                "failed: ${e.javaClass.simpleName}"
            }
            result.putString(name, said.trim())
            tell(if (said.startsWith("ok")) PASSED else FAILED, name, index, ".")
        }
        result.putString("verdict", if (failed == 0) "ok" else "failed")
        finish(Activity.RESULT_OK, result)
    }

    /** The status that `am instrument -r` and Test Lab count as one test. */
    private fun tell(code: Int, name: String, index: Int, stream: String) {
        val status = Bundle()
        status.putString("class", javaClass.name)
        status.putString("test", name)
        status.putInt("numtests", names.size)
        status.putInt("current", index + 1)
        status.putString(REPORT_KEY_STREAMRESULT, stream)
        sendStatus(code, status)
    }

    private companion object {
        const val DEFAULT_SECONDS = 20

        /** The codes of a test's start, its pass and its failure, as `am` reads them. */
        const val START = 1
        const val PASSED = 0
        const val FAILED = -2
    }
}

/** A check that failed, with a fixed sentence and numbers: no name of a file and no secret. */
internal class LabFailure(message: String) : Exception(message)

internal fun check(holds: Boolean, message: () -> String) {
    if (!holds) throw LabFailure(message())
}
