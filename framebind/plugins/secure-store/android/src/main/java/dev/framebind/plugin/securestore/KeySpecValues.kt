package dev.framebind.plugin.securestore

import android.security.keystore.KeyProperties

/**
 * What the store's key is made with, as plain values: the builder that takes them is a stub in a
 * JVM test. Apps in use have a key of these values under [ALIAS], so none of them changes.
 *
 * It asks for no user, no unlocked phone and no StrongBox.
 */
internal object KeySpecValues {
    const val PROVIDER = "AndroidKeyStore"
    const val ALIAS = "framebind.secure_store.key1"
    const val ALGORITHM = KeyProperties.KEY_ALGORITHM_AES
    const val SIZE_BITS = 256
    const val PURPOSES = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    const val BLOCK_MODE = KeyProperties.BLOCK_MODE_GCM
    const val PADDING = KeyProperties.ENCRYPTION_PADDING_NONE

    /** The Keystore then makes every IV itself and refuses one of the app's. */
    const val RANDOMIZED_ENCRYPTION = true

    const val TRANSFORMATION = "AES/GCM/NoPadding"
}
