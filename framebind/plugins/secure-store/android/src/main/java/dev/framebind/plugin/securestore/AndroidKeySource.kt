package dev.framebind.plugin.securestore

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyInfo
import android.security.keystore.KeyProperties
import java.security.KeyStore
import java.security.KeyStoreException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec

internal class AndroidKeySource(
    private val sdk: Int = Build.VERSION.SDK_INT,
    private val openKeyStore: () -> KeyStore = {
        KeyStore.getInstance(KeySpecValues.PROVIDER).apply { load(null) }
    },
) : KeySource {
    /**
     * From API 31 `getKey` returns null only for a missing key and throws otherwise. On API 30 it
     * also returns null when the Keystore service does not answer, and a new key would then replace
     * the good one. So there a null counts only if the service answers in between: a delete throws
     * when it does not. `containsAlias` cannot be used, as it returns false for every failure on
     * every API.
     */
    override fun find(): SecretKey? {
        val store = openKeyStore()
        val key = store.getKey(KeySpecValues.ALIAS, null) ?: run {
            if (sdk >= Build.VERSION_CODES.S) return null
            store.deleteEntry(NO_KEY_ALIAS)
            store.getKey(KeySpecValues.ALIAS, null) ?: return null
        }
        return key as? SecretKey ?: throw KeyStoreException()
    }

    override fun make(): SecretKey {
        val spec = KeyGenParameterSpec.Builder(KeySpecValues.ALIAS, KeySpecValues.PURPOSES)
            .setKeySize(KeySpecValues.SIZE_BITS)
            .setBlockModes(KeySpecValues.BLOCK_MODE)
            .setEncryptionPaddings(KeySpecValues.PADDING)
            .setRandomizedEncryptionRequired(KeySpecValues.RANDOMIZED_ENCRYPTION)
            .build()
        val generator = KeyGenerator.getInstance(KeySpecValues.ALGORITHM, KeySpecValues.PROVIDER)
        generator.init(spec)
        return generator.generateKey()
    }

    @Suppress("DEPRECATION") // isInsideSecureHardware is all that API 30 has.
    override fun holderOf(key: SecretKey): KeyHolder {
        val factory = SecretKeyFactory.getInstance(key.algorithm, KeySpecValues.PROVIDER)
        val info = factory.getKeySpec(key, KeyInfo::class.java) as KeyInfo
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            holderAt(info.securityLevel)
        } else {
            holderWithoutLevel(info.isInsideSecureHardware)
        }
    }

    override fun delete() = openKeyStore().deleteEntry(KeySpecValues.ALIAS)

    companion object {
        /** No key ever has this alias. */
        const val NO_KEY_ALIAS = "framebind.secure_store.none"

        fun holderAt(level: Int): KeyHolder = when (level) {
            KeyProperties.SECURITY_LEVEL_STRONGBOX -> KeyHolder.STRONG_BOX
            KeyProperties.SECURITY_LEVEL_TRUSTED_ENVIRONMENT -> KeyHolder.TRUSTED_ENVIRONMENT
            // "At least" a trusted environment, as the constant's documentation says.
            KeyProperties.SECURITY_LEVEL_UNKNOWN_SECURE -> KeyHolder.TRUSTED_ENVIRONMENT
            KeyProperties.SECURITY_LEVEL_SOFTWARE -> KeyHolder.SOFTWARE
            else -> KeyHolder.UNKNOWN
        }

        /** API 30 says no more than this. */
        fun holderWithoutLevel(isInsideSecureHardware: Boolean): KeyHolder =
            if (isInsideSecureHardware) KeyHolder.TRUSTED_ENVIRONMENT else KeyHolder.SOFTWARE
    }
}

/**
 * Names no provider: the platform picks the Keystore's for its keys, and JVM tests get the JDK's.
 */
internal class PlatformCipher : KeyCipher {
    private val cipher = Cipher.getInstance(KeySpecValues.TRANSFORMATION)

    override fun beginSeal(key: SecretKey) = cipher.init(Cipher.ENCRYPT_MODE, key)

    override fun beginOpen(key: SecretKey, iv: ByteArray) =
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(BlobCodec.TAG_BYTES * 8, iv))

    override val iv: ByteArray? get() = cipher.iv

    override fun addAssociatedData(data: ByteArray) = cipher.updateAAD(data)

    override fun finish(input: ByteArray): ByteArray? = cipher.doFinal(input)
}
