package dev.framebind.plugin.securestore

import android.security.keystore.KeyProperties

/**
 * The key's properties, as plain values because the builder is a stub on the JVM. Installed apps
 * have keys made with these under [ALIAS], so none may change. No user authentication, unlocked
 * phone or StrongBox is required.
 */
internal object KeySpecValues {
    const val PROVIDER = "AndroidKeyStore"
    const val ALIAS = "framebind.secure_store.key1"
    const val ALGORITHM = KeyProperties.KEY_ALGORITHM_AES
    const val SIZE_BITS = 256
    const val PURPOSES = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    const val BLOCK_MODE = KeyProperties.BLOCK_MODE_GCM
    const val PADDING = KeyProperties.ENCRYPTION_PADDING_NONE

    /** The Keystore makes every IV and refuses the app's. */
    const val RANDOMIZED_ENCRYPTION = true

    const val TRANSFORMATION = "AES/GCM/NoPadding"
}
