package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.MessageWriter

/** The host zero-fills each reply once Rust has copied it, as the channel is sensitive. */
internal object StoreReply {
    fun empty(): ByteArray = message().finish()

    fun none(): ByteArray = message().u8(0).finish()

    /** The caller zero-fills [secret]. */
    fun found(secret: ByteArray): ByteArray = message().u8(1).bytes(secret).finish()

    fun deleted(wasThere: Boolean): ByteArray = message().bool(wasThere).finish()

    fun security(holder: KeyHolder): ByteArray =
        message().u8(READERS_THIS_APP).u8(holder.code).finish()

    private fun message() = MessageWriter().u8(StoreRequest.VERSION)

    /** Other values belong to platforms that protect less. */
    private const val READERS_THIS_APP = 1
}
