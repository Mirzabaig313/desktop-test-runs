package dev.framebind.host.plugin

internal const val MAX_QUEUED_BYTES = 16L shl 20
internal const val MAX_QUEUED_CALLS = 1_024
private const val FIRST_REQUEST_CODE = 0x7000
private const val LAST_REQUEST_CODE = 0xffff
const val MAX_PENDING_REQUESTS = LAST_REQUEST_CODE - FIRST_REQUEST_CODE + 1
val IDLE_THREAD_KEEP_ALIVE_MS: Long = 30_000L // keeps a thread
