package dev.framebind.composetwin

enum class ClipState { NONE, COPIED, CLEARED, KEPT }

object ClipboardModel {
    const val CLEAR_AFTER_MS = 60_000L

    const val TEST_SECRET = "twin-test-secret-0000"

    const val COPY_LABEL = "Copy test secret"

    private const val SENSITIVE_API = 33

    fun marksSensitive(sdkInt: Int): Boolean = sdkInt >= SENSITIVE_API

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
