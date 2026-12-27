package dev.framebind.plugin.securestore

import java.io.File
import javax.crypto.SecretKey

/**
 * What each call does with the files and the key, from the check of the hardware on. Every method
 * runs on a thread of the plugin's own, may block, and throws a [StoreException] and nothing else
 * of what it expects. One call at a time runs, but for [unlock] beside it.
 *
 * - Before each call: [StoreErrorCode.LOCKED] while [isUnlocked] says no. The Keystore does not
 *   say it for a key like this one, and the app's folder then shows other names.
 * - `app_only` needs no check: no other app can read the files or use the key.
 * - No failure deletes a file, or a key that was there before the call.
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
     * Keeps [secret], which the caller owns. A put whose call nobody waits for any more
     * ([isWanted]) stores nothing if that is known before the new file takes the name.
     *
     * The key is made last of all, so a put that is refused makes none. A key made here that no
     * hardware holds is therefore refused only then, and deleted.
     */
    fun put(name: String, secret: ByteArray, switches: Switches, isWanted: () -> Boolean) {
        requireUnlocked()
        files.open(makesFolder = true).use { blobs ->
            val judged = requireStrength(switches)
            when (blobs.look(name)) {
                // To replace it would lose the newer secret to an older app.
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

    /** The secret of [name], which the caller zero-fills, or null when there is none. */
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

    /** An app reads "none" as a lost secret, so it is said only when a second look agrees. */
    private fun nothing(blobs: OpenBlobs, name: String): ByteArray? {
        requireUnlocked()
        return when (blobs.look(name)) {
            Kept.NOTHING -> null
            Kept.SECRET -> throw StoreException(StoreErrorCode.UNAVAILABLE)
            Kept.UNKNOWN_VERSION -> throw StoreException(StoreErrorCode.UNKNOWN_VERSION)
        }
    }

    /** Deletes the secret of [name], of whatever form; whether it was there. */
    fun delete(name: String): Boolean {
        requireUnlocked()
        return files.open(makesFolder = false).use { it.delete(name) }
    }

    /**
     * Deletes every secret and then the key, so a copy of a file from before is dead too. In the
     * other order a kill in between would leave files that say their key was lost.
     */
    fun clear() {
        requireUnlocked()
        files.open(makesFolder = true).use { blobs ->
            blobs.deleteAll()
            keystore { keys.delete() }
        }
    }

    /** What holds the key. It makes none. */
    fun security(): KeyHolder {
        requireUnlocked()
        return files.open(makesFolder = false).use {
            val key = keystore { keys.find() }
            if (key == null) KeyHolder.NOT_MADE else keystore { keys.holderOf(key) }
        }
    }

    /**
     * Whether the store can be used now; there is no window to show. It takes no lock of the
     * files: it can run beside a call that has it.
     */
    fun unlock(switches: Switches) {
        requireUnlocked()
        requireStrength(switches)
        keystore { keys.find() }
    }

    /** What an `unlock` beside another one is judged by before it is refused. */
    fun checkStrength(switches: Switches) {
        requireUnlocked()
        requireStrength(switches)
    }

    private fun requireUnlocked() {
        if (!keystore(isUnlocked)) throw StoreException(StoreErrorCode.LOCKED)
    }

    /**
     * For a store that asks for hardware: the key there is has to be held by some, and is given
     * back, so the key that was judged is the one that is used. With no key nothing is known yet,
     * and a put finds out by making one. Null too for a store that does not ask.
     */
    private fun requireStrength(switches: Switches): SecretKey? =
        if (switches.needsHardware) findKey(switches) else null

    /** The key, or null when there is none. No key that is too weak for [switches] is given. */
    private fun findKey(switches: Switches): SecretKey? {
        val key = keystore { keys.find() } ?: return null
        if (switches.needsHardware) requireHardware(key)
        return key
    }

    /** `NO_HARDWARE` only for a key that is in software for certain. */
    private fun requireHardware(key: SecretKey) {
        when (keystore { keys.holderOf(key) }) {
            KeyHolder.STRONG_BOX, KeyHolder.TRUSTED_ENVIRONMENT -> {}
            KeyHolder.SOFTWARE -> throw StoreException(StoreErrorCode.NO_HARDWARE)
            KeyHolder.UNKNOWN, KeyHolder.NOT_MADE ->
                throw StoreException(StoreErrorCode.UNAVAILABLE)
        }
    }

    /** Makes the key, which is not there. One that is too weak for [switches] goes again. */
    private fun makeKey(switches: Switches): SecretKey {
        val key = keystore { keys.make() }
        if (!switches.needsHardware) return key
        try {
            requireHardware(key)
        } catch (e: StoreException) {
            try {
                keys.delete()
            } catch (ignored: Exception) {
                // The key stays and holds no secret. A store with hardware refuses it by its level.
            }
            throw e
        }
        return key
    }

    /** Asks the system: each failure is [StoreErrorCode.UNAVAILABLE]. */
    private inline fun <T> keystore(ask: () -> T): T = try {
        ask()
    } catch (e: Exception) {
        throw StoreException(StoreErrorCode.UNAVAILABLE)
    }
}
