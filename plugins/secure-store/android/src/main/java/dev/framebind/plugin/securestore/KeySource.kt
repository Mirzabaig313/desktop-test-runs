package dev.framebind.plugin.securestore

import java.security.GeneralSecurityException
import javax.crypto.SecretKey

internal enum class KeyHolder(val code: Int) {
    STRONG_BOX(1),
    TRUSTED_ENVIRONMENT(2),
    SOFTWARE(5),

    /** The system does not say. Not counted as hardware. */
    UNKNOWN(7),
    NOT_MADE(8),
}

/**
 * The store's one key. A [SecretKey] is a handle: no key byte is in the app's process. Methods may
 * throw what the system throws, and may block.
 */
internal interface KeySource {
    /**
     * Null only if there is certainly no key: a put then makes one and a get reports it lost. A
     * doubt throws.
     */
    fun find(): SecretKey?

    /** Replaces any earlier key, so only after [find] returned null. */
    fun make(): SecretKey

    fun holderOf(key: SecretKey): KeyHolder

    /** Nothing if there is none. */
    fun delete()
}

internal interface KeyCipher {
    /** The cipher picks the IV. */
    @Throws(GeneralSecurityException::class)
    fun beginSeal(key: SecretKey)

    @Throws(GeneralSecurityException::class)
    fun beginOpen(key: SecretKey, iv: ByteArray)

    val iv: ByteArray?

    fun addAssociatedData(data: ByteArray)

    /** The caller owns both arrays. */
    @Throws(GeneralSecurityException::class)
    fun finish(input: ByteArray): ByteArray?
}
