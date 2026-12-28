package dev.framebind.plugin.securestore

import java.io.File
import javax.crypto.SecretKey

/**
 * The calls, from the hardware check on. Each runs on a plugin thread, may block and throws
 * [StoreException]. One runs at a time, [unlock] beside it.
 *
 * Each call is [StoreErrorCode.LOCKED] while [isUnlocked] is false: the Keystore does not say so
 * for a key like this, and the app's folder then shows other names. No failure deletes a file, or a
 * key that existed before the call.
 */
internal class SecretStore(
    private val isUnlocked: () -> Boolean,
    private val keys: KeySource,
    private val files: BlobFiles,
    newCipher: () -> KeyCipher,
) {
    constructor(
        isUnlocked: () -> Boolean,
        folder: () -> File,
    ) : this(isUnlocked, AndroidKeySource(), BlobFiles(folder, FileDisk), ::PlatformCipher)

    private val cipher = SecretCipher(newCipher)

    /**
     * Nothing is stored if the call is known to be unwanted before the rename. The key is made
     * last, so a refused put makes none, and a new key without the required hardware is deleted.
     */
    fun put(name: String, secret: ByteArray, switches: Switches, isWanted: () -> Boolean) {
        requireUnlocked()
        files.open(makesFolder = true).use { blobs ->
            val judged = requireStrength(switches)
            when (blobs.look(name)) {
                // Replacing it would lose a newer version's secret to an older app.
                Kept.UNKNOWN_VERSION -> throw StoreException(StoreErrorCode.UNKNOWN_VERSION)
                Kept.NOTHING -> if (blobs.count() >= SecureStorePlugin.MAX_SECRETS) {
                    throw StoreException(StoreErrorCode.FULL)
                }
                Kept.SECRET -> {}
            }
            if (!isWanted()) throw StoreException(StoreErrorCode.CANCELLED)
            val key = judged ?: findKey(switches) ?: makeKey(switches)
            val blob = cipher.seal(key, name, secret)
            blobs.write(name, BlobCodec.encode(blob), isWanted)
        }
    }

    /** Null if there is none. The caller zero-fills the result. */
    fun get(name: String, switches: Switches): ByteArray? {
        requireUnlocked()
        return files.open(makesFolder = false).use { blobs ->
            val judged = requireStrength(switches)
            val file = blobs.read(name) ?: return@use nothing(blobs, name)
            val blob = BlobCodec.decode(file)
            val key = judged ?: findKey(switches)
                ?: throw StoreException(StoreErrorCode.KEY_LOST)
            cipher.open(key, name, blob)
        }
    }

    /** An app reads "none" as a lost secret, so a second look must agree. */
    private fun nothing(blobs: OpenBlobs, name: String): ByteArray? {
        requireUnlocked()
        return when (blobs.look(name)) {
            Kept.NOTHING -> null
            Kept.SECRET -> throw StoreException(StoreErrorCode.UNAVAILABLE)
            Kept.UNKNOWN_VERSION -> throw StoreException(StoreErrorCode.UNKNOWN_VERSION)
        }
    }

    fun delete(name: String): Boolean {
        requireUnlocked()
        return files.open(makesFolder = false).use { it.delete(name) }
    }

    /**
     * Files first, then the key, so an old copy of a file is dead too. The other order, with a kill
     * in between, would leave files that report a lost key.
     */
    fun clear() {
        requireUnlocked()
        files.open(makesFolder = true).use { blobs ->
            blobs.deleteAll()
            keystore { keys.delete() }
        }
    }

    /** Never creates a key. */
    fun security(): KeyHolder {
        requireUnlocked()
        return files.open(makesFolder = false).use {
            val key = keystore { keys.find() }
            if (key == null) KeyHolder.NOT_MADE else keystore { keys.holderOf(key) }
        }
    }

    /** Takes no file lock, so it can run beside a call that has it. */
    fun unlock(switches: Switches) {
        requireUnlocked()
        requireStrength(switches)
        keystore { keys.find() }
    }

    /** Checked before an `unlock` is refused as busy. */
    fun checkStrength(switches: Switches) {
        requireUnlocked()
        requireStrength(switches)
    }

    private fun requireUnlocked() {
        if (!keystore(isUnlocked)) throw StoreException(StoreErrorCode.LOCKED)
    }

    /**
     * The existing key must satisfy [switches] and is returned, so the key judged is the key used.
     * Null if there is none or the store does not ask.
     */
    private fun requireStrength(switches: Switches): SecretKey? =
        if (switches.needsHardware) findKey(switches) else null

    /** A key too weak for [switches] is not returned. */
    private fun findKey(switches: Switches): SecretKey? {
        val key = keystore { keys.find() } ?: return null
        if (switches.needsHardware) requireHardware(key)
        return key
    }

    /** Only for a key certainly in software. */
    private fun requireHardware(key: SecretKey) {
        when (keystore { keys.holderOf(key) }) {
            KeyHolder.STRONG_BOX, KeyHolder.TRUSTED_ENVIRONMENT -> {}
            KeyHolder.SOFTWARE -> throw StoreException(StoreErrorCode.NO_HARDWARE)
            KeyHolder.UNKNOWN, KeyHolder.NOT_MADE ->
                throw StoreException(StoreErrorCode.UNAVAILABLE)
        }
    }

    /** A new key that is too weak is deleted again. */
    private fun makeKey(switches: Switches): SecretKey {
        val key = keystore { keys.make() }
        if (!switches.needsHardware) return key
        try {
            requireHardware(key)
        } catch (e: StoreException) {
            try {
                keys.delete()
            } catch (ignored: Exception) {
                // The key stays, holds no secret and is refused by its level.
            }
            throw e
        }
        return key
    }

    private inline fun <T> keystore(ask: () -> T): T = try {
        ask()
    } catch (e: Exception) {
        throw StoreException(StoreErrorCode.UNAVAILABLE)
    }
}
