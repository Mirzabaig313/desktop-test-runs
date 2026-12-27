package dev.framebind.plugin.securestore

import java.security.GeneralSecurityException
import javax.crypto.SecretKey

/** What holds the key. Each [code] is the wire's; Rust twin `KeyHolder`. */
internal enum class KeyHolder(val code: Int) {
    STRONG_BOX(1),
    TRUSTED_ENVIRONMENT(2),
    SOFTWARE(5),

    /** The system does not say. It does not pass for hardware. */
    UNKNOWN(7),
    NOT_MADE(8),
}

/**
 * The one key of the store, as the system keeps it. A [SecretKey] is a handle: no byte of the key
 * is in the app's process.
 *
 * Any method may throw what the system throws, which [SecretStore] turns into
 * [StoreErrorCode.UNAVAILABLE]. A call may block.
 */
internal interface KeySource {
    /**
     * The key, or null when it is certain that there is none: a put then makes one, and a get says
     * that the key is lost. A doubt is an exception.
     */
    fun find(): SecretKey?

    /** Makes the key. It takes the place of an earlier one, so [find] has to be null first. */
    fun make(): SecretKey

    /** What holds [key]. */
    fun holderOf(key: SecretKey): KeyHolder

    /** Deletes the key; nothing when there is none. */
    fun delete()
}

/** One use of the cipher `AES/GCM/NoPadding`. */
internal interface KeyCipher {
    /** Begins to encrypt under [key], with an IV of the cipher's own. */
    @Throws(GeneralSecurityException::class)
    fun beginSeal(key: SecretKey)

    /** Begins to decrypt under [key]. */
    @Throws(GeneralSecurityException::class)
    fun beginOpen(key: SecretKey, iv: ByteArray)

    /** The IV in use; null when the cipher gives none. */
    val iv: ByteArray?

    fun addAssociatedData(data: ByteArray)

    /** The whole message through the cipher. The caller owns both arrays. */
    @Throws(GeneralSecurityException::class)
    fun finish(input: ByteArray): ByteArray?
}
