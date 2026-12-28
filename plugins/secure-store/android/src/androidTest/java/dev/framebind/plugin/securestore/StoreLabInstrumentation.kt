package dev.framebind.plugin.securestore

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle

/**
 * Runs [StoreLab] against the real Keystore and app folder, without a test library: `am instrument
 * -w -e step <name>`, or all of [StoreLab.IN_ONE_RUN]. Other steps are driven by
 * `scripts/lab-secure-store.sh`, which stops, reinstalls or kills between them. It logs nothing.
 */
class StoreLabInstrumentation : Instrumentation() {
    private var names: List<String> = emptyList()
    private var seconds = 0

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        names = arguments?.getString("step")?.let(::listOf) ?: StoreLab.IN_ONE_RUN
        seconds = arguments?.getString("seconds")?.toIntOrNull() ?: DEFAULT_SECONDS
        start()
    }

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
                // The message can hold a path; the class is enough.
                failed++
                "failed: ${e.javaClass.simpleName}"
            }
            result.putString(name, said.trim())
            tell(if (said.startsWith("ok")) PASSED else FAILED, name, index, ".")
        }
        result.putString("verdict", if (failed == 0) "ok" else "failed")
        finish(Activity.RESULT_OK, result)
    }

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

        const val START = 1
        const val PASSED = 0
        const val FAILED = -2
    }
}

/** A fixed sentence and numbers, no file name and no secret. */
internal class LabFailure(message: String) : Exception(message)

internal fun check(holds: Boolean, message: () -> String) {
    if (!holds) throw LabFailure(message())
}
