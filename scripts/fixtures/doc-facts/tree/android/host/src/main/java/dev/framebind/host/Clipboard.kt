package dev.framebind.host

object Clipboard {
    private const val MAX_PASTE_UNITS = 512 * 1024
    private const val READ_TIMEOUT_S = 2L
    private const val SENSITIVE_CLEAR_MS = 60_000L
    const val MAX_QUEUED_READS = 1
}
internal const val MAX_PASTE_BYTES = MAX_QUEUED_BYTES / 2
