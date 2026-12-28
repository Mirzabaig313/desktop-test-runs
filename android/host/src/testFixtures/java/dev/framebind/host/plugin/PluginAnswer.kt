package dev.framebind.host.plugin

/**
 * For tests: the answer that a [PluginCall] from [PluginTesting.forTest] gave, as Rust would get
 * it.
 */
sealed class PluginAnswer {
    /**
     * [PluginCall.reply]. [payload] is a copy, so it stays readable after a sensitive reply. Two
     * replies with the same bytes are equal.
     */
    class Reply(val payload: ByteArray) : PluginAnswer() {
        override fun equals(other: Any?) = other is Reply && payload.contentEquals(other.payload)

        override fun hashCode() = payload.contentHashCode()

        /** Never prints the bytes. */
        override fun toString() = "Reply(len=${payload.size})"
    }

    /** [PluginCall.error], or what the bridge answers when [Plugin.onCall] threw. */
    data class Error(val code: Int, val message: String) : PluginAnswer()

    /** [PluginCall.unknownMethod]. */
    data object UnknownMethod : PluginAnswer()

    /** [PluginCall.badMessage]. */
    data object BadMessage : PluginAnswer()

    /** A reply over [Plugin.maxMessage], which the bridge does not send. */
    data object TooLarge : PluginAnswer()
}
