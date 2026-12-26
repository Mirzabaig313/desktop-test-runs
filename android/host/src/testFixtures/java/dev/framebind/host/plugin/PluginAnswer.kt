package dev.framebind.host.plugin

/**
 * Tests only (`:host`'s test fixtures; never in the app). The one answer a [PluginCall] built by
 * [PluginTesting.forTest] gave, as Rust would receive it from the bridge. `toString` never prints
 * a payload's bytes, only its length.
 */
sealed class PluginAnswer {
    /**
     * [PluginCall.reply] within [Plugin.maxMessage]. [payload] is a copy taken before the call
     * zero-filled the plugin's array, so it stays readable after a sensitive reply. Two replies
     * are equal when their bytes are.
     */
    class Reply(val payload: ByteArray) : PluginAnswer() {
        /** Equal bytes. */
        override fun equals(other: Any?) = other is Reply && payload.contentEquals(other.payload)

        /** From the bytes, consistent with [equals]. */
        override fun hashCode() = payload.contentHashCode()

        /** The length only. */
        override fun toString() = "Reply(len=${payload.size})"
    }

    /** [PluginCall.error], or a plugin error the bridge sends for an [Plugin.onCall] that threw. */
    data class Error(val code: Int, val message: String) : PluginAnswer()

    /** [PluginCall.unknownMethod]. */
    data object UnknownMethod : PluginAnswer()

    /** [PluginCall.badMessage]. */
    data object BadMessage : PluginAnswer()

    /**
     * [PluginCall.reply] with more than [Plugin.maxMessage] bytes: the bridge does not send it
     * and answers the call "too large" instead (Rust's `PluginError::TooLarge`).
     */
    data object TooLarge : PluginAnswer()
}
