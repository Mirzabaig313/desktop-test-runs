package dev.framebind.plugin.securestore

/** A stored secret as its file holds it: the Keystore's [iv], and [sealed] with its tag. */
internal class Blob(val iv: ByteArray, val sealed: ByteArray)

/** What the first two bytes of a file say. */
internal enum class BlobForm {
    /** The form this version writes. */
    KNOWN,

    /** A newer version of the app wrote it. */
    UNKNOWN_VERSION,

    /** No version of the app writes this. */
    DAMAGED,
}

/**
 * The file of one secret, format version 1:
 *
 * | Bytes | What |
 * | --- | --- |
 * | 0 | the format's version, 1 |
 * | 1 | the key's id, 1: the key of [KeySpecValues.ALIAS] |
 * | 2 to 13 | the IV that the Keystore made |
 * | 14 to the end | the ciphertext of AES-256-GCM and its tag of 16 bytes |
 *
 * The secret's name is in the associated data, so a file moved to another name does not open.
 * Files of apps in use have this form: a change of it takes the next version.
 */
internal object BlobCodec {
    const val VERSION = 1
    const val KEY_ID = 1
    const val IV_BYTES = 12
    const val TAG_BYTES = 16
    const val HEAD_BYTES = 2
    private const val PREFIX_BYTES = HEAD_BYTES + IV_BYTES

    /**
     * The largest file of this version: [SecureStorePlugin.MAX_SECRET_BYTES] and the 30 bytes
     * around them. A reader stops one byte past it.
     */
    const val MAX_BLOB_BYTES = 16_414

    /**
     * What a file of a newer version or with a newer key's id is: a get and a put answer
     * [StoreErrorCode.UNKNOWN_VERSION] and the file stays. The one place that decides it: with
     * [BlobForm.DAMAGED] here a get answers [StoreErrorCode.CORRUPT] and a put replaces the file.
     */
    private val OF_A_NEWER_VERSION = BlobForm.UNKNOWN_VERSION

    /**
     * Judges a file by its first [HEAD_BYTES] bytes, whatever its size. No version writes a 0, so
     * a file of zeros, as a power cut can leave one, is damaged and a put may replace it.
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

    /** The byte at [index] as 0 to 255, and 0 past the end. */
    private fun numberAt(head: ByteArray, index: Int): Int =
        head.getOrElse(index) { 0 }.toInt() and 0xff

    /**
     * Reads a [file] of any content.
     *
     * @throws StoreException [StoreErrorCode.UNKNOWN_VERSION] or [StoreErrorCode.CORRUPT], the
     * latter also for a secret of no bytes or over [SecureStorePlugin.MAX_SECRET_BYTES].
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

    /** The bytes of the file. */
    fun encode(blob: Blob): ByteArray =
        byteArrayOf(VERSION.toByte(), KEY_ID.toByte()) + blob.iv + blob.sealed

    /**
     * The associated data of the secret [name], which has passed the name's rule and so has a
     * length of one byte: the channel's name, a 0, the version, the key's id, the length and
     * the name.
     */
    fun associatedData(name: String): ByteArray {
        val bytes = name.toByteArray(Charsets.US_ASCII)
        return SecureStorePlugin.CHANNEL.toByteArray(Charsets.US_ASCII) +
            byteArrayOf(0, VERSION.toByte(), KEY_ID.toByte(), bytes.size.toByte()) + bytes
    }
}
