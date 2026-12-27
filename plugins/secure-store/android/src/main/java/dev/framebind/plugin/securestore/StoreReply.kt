package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.MessageWriter

/**
 * The replies, in the layout of `plugins/secure-store/wire-vectors.txt`. The host zero-fills the
 * array of each once Rust copied it, the channel being sensitive.
 */
internal object StoreReply {
    /** The reply of a put, a clear and an unlock. */
    fun empty(): ByteArray = message().finish()

    /** The reply of a get that found nothing. */
    fun none(): ByteArray = message().u8(0).finish()

    /** The reply of a get that found [secret], which the caller still owns and zero-fills. */
    fun found(secret: ByteArray): ByteArray = message().u8(1).bytes(secret).finish()

    /** The reply of a delete: whether the secret was there. */
    fun deleted(wasThere: Boolean): ByteArray = message().bool(wasThere).finish()

    /** The reply of a security: this app alone reads the store, and [holder] has the key. */
    fun security(holder: KeyHolder): ByteArray =
        message().u8(READERS_THIS_APP).u8(holder.code).finish()

    private fun message() = MessageWriter().u8(StoreRequest.VERSION)

    /** Rust twin `Readers::ThisApp`. The other value belongs to platforms that keep less. */
    private const val READERS_THIS_APP = 1
}
