package dev.framebind.composetwin

/** What the clipboard page tells about its test clip. */
enum class ClipState { NONE, COPIED, CLEARED, KEPT }

/**
 * The clipboard page's plain Kotlin (part S, task 19, G4): a test secret copied the way a native
 * app copies one, and the decisions of its 60 s handler. Plain Kotlin, so the JVM tests run every
 * branch; the platform calls are in [ClipboardCopy].
 */
object ClipboardModel {
    /** The handler's delay: the gallery's `SENSITIVE_CLIP_MS`. */
    const val CLEAR_AFTER_MS = 60_000L

    /** A fixed fake: never a real secret. */
    const val TEST_SECRET = "twin-test-secret-0000"

    const val COPY_LABEL = "Copy test secret"

    /** `ClipDescription.EXTRA_IS_SENSITIVE` exists from API 33. */
    private const val SENSITIVE_API = 33

    fun marksSensitive(sdkInt: Int): Boolean = sdkInt >= SENSITIVE_API

    /**
     * Whether the handler clears the clip. [readableStamp] is the clipboard's
     * `ClipDescription.getTimestamp()`, null when it cannot be read (Android gives it only to an
     * app with input focus, so null is the app in the background): that clears blind, as does a
     * copy whose own stamp is unknown (0). A clip with another stamp is one the user copied
     * since, and stays.
     */
    fun shouldClear(ourStamp: Long, readableStamp: Long?): Boolean =
        ourStamp <= 0L || readableStamp == null || readableStamp == ourStamp

    fun stateAfterTimer(cleared: Boolean): ClipState =
        if (cleared) ClipState.CLEARED else ClipState.KEPT

    fun statusLine(state: ClipState): String = when (state) {
        ClipState.NONE -> "Clip: none"
        ClipState.COPIED -> "Clip: copied, clear due in 60 s"
        ClipState.CLEARED -> "Clip: cleared"
        ClipState.KEPT -> "Clip: replaced, kept"
    }
}
