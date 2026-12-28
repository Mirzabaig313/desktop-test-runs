package dev.framebind.plugin.securestore

internal class Blob(val iv: ByteArray, val sealed: ByteArray)

internal enum class BlobForm {
    KNOWN,

    UNKNOWN_VERSION,

    DAMAGED,
}

/**
 * The file of one secret, format version 1:
 *
 * | Bytes | What |
 * | --- | --- |
 * | 0 | the format's version, 1 |
 * | 1 | the key's id, 1: the key of [KeySpecValues.ALIAS] |
 * | 2 to 13 | the IV the Keystore made |
 * | 14 to the end | AES-256-GCM ciphertext and its 16 byte tag |
 *
 * The secret's name is in the associated data, so a file moved to another name does not open.
 * Installed apps have files of this form: a change takes the next version.
 */
internal object BlobCodec {
    const val VERSION = 1
    const val KEY_ID = 1
    const val IV_BYTES = 12
    const val TAG_BYTES = 16
    const val HEAD_BYTES = 2
    private const val PREFIX_BYTES = HEAD_BYTES + IV_BYTES

    /** The largest secret and the 30 bytes around it. A reader stops one byte past this. */
    const val MAX_BLOB_BYTES = 16_414

    /**
     * A newer version or key id answers [StoreErrorCode.UNKNOWN_VERSION] to a get and a put, and
     * the file stays. As [BlobForm.DAMAGED] a put would replace it.
     */
    private val OF_A_NEWER_VERSION = BlobForm.UNKNOWN_VERSION

    /**
     * No version writes a 0, so a file of zeros, as a power cut can leave, is damaged and may be
     * replaced.
     */
    fun formOf(head: ByteArray): BlobForm {
        val version = numberAt(head, 0)
        val keyId = numberAt(head, 1)
        return when {
            version > VERSION -> OF_A_NEWER_VERSION
            version == 0 || keyId == 0 -> BlobForm.DAMAGED
            keyId > KEY_ID -> OF_A_NEWER_VERSION
            else -> BlobForm.KNOWN
        }
    }

    private fun numberAt(head: ByteArray, index: Int): Int =
        head.getOrElse(index) { 0 }.toInt() and 0xff

    /**
     * @throws StoreException [StoreErrorCode.UNKNOWN_VERSION] or [StoreErrorCode.CORRUPT], the
     * latter also for a secret that is empty or too long.
     */
    fun decode(file: ByteArray): Blob {
        when (formOf(file)) {
            BlobForm.UNKNOWN_VERSION -> throw StoreException(StoreErrorCode.UNKNOWN_VERSION)
            BlobForm.DAMAGED -> throw StoreException(StoreErrorCode.CORRUPT)
            BlobForm.KNOWN -> {}
        }
        val secretSize = file.size - PREFIX_BYTES - TAG_BYTES
        if (secretSize !in 1..SecureStorePlugin.MAX_SECRET_BYTES) {
            throw StoreException(StoreErrorCode.CORRUPT)
        }
        return Blob(
            file.copyOfRange(HEAD_BYTES, PREFIX_BYTES),
            file.copyOfRange(PREFIX_BYTES, file.size),
        )
    }

    fun encode(blob: Blob): ByteArray =
        byteArrayOf(VERSION.toByte(), KEY_ID.toByte()) + blob.iv + blob.sealed

    /**
     * The channel's name, 0, the version, the key id, the name's length (one byte) and the name.
     */
    fun associatedData(name: String): ByteArray {
        val bytes = name.toByteArray(Charsets.US_ASCII)
        return SecureStorePlugin.CHANNEL.toByteArray(Charsets.US_ASCII) +
            byteArrayOf(0, VERSION.toByte(), KEY_ID.toByte(), bytes.size.toByte()) + bytes
    }
}
