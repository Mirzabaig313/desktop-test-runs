package dev.framebind.plugin.securestore

import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.UserNotAuthenticatedException
import javax.crypto.AEADBadTagException
import javax.crypto.IllegalBlockSizeException
import javax.crypto.SecretKey

internal class SecretCipher(private val newCipher: () -> KeyCipher) {
    fun seal(key: SecretKey, name: String, secret: ByteArray): Blob = answering(::sealAnswer) {
        val cipher = newCipher()
        cipher.beginSeal(key)
        // Copied before `finish`, after which a cipher may start over.
        val iv = cipher.iv?.copyOf()
        cipher.addAssociatedData(BlobCodec.associatedData(name))
        val sealed = cipher.finish(secret)
        // A file of another shape could never be read back.
        if (iv?.size != BlobCodec.IV_BYTES || sealed?.size != secret.size + BlobCodec.TAG_BYTES) {
            throw StoreException(StoreErrorCode.UNAVAILABLE)
        }
        Blob(iv, sealed)
    }

    /** The caller zero-fills the result. */
    fun open(key: SecretKey, name: String, blob: Blob): ByteArray = answering(::openAnswer) {
        val cipher = newCipher()
        cipher.beginOpen(key, blob.iv)
        cipher.addAssociatedData(BlobCodec.associatedData(name))
        val secret = cipher.finish(blob.sealed)
            ?: throw StoreException(StoreErrorCode.UNAVAILABLE)
        if (secret.size != blob.sealed.size - BlobCodec.TAG_BYTES) {
            secret.fill(0)
            throw StoreException(StoreErrorCode.CORRUPT)
        }
        secret
    }

    companion object {
        /**
         * [StoreErrorCode.KEY_LOST] and [StoreErrorCode.CORRUPT] tell an app to give the secret up,
         * so only exceptions that prove it map to them.
         */
        fun openAnswer(failure: Throwable): StoreErrorCode = when (val cause = said(failure)) {
            is KeyPermanentlyInvalidatedException -> StoreErrorCode.KEY_LOST
            is AEADBadTagException -> StoreErrorCode.CORRUPT
            else -> commonAnswer(cause)
        }

        /**
         * A key that disappeared is [StoreErrorCode.UNAVAILABLE]: the old secret is untouched and
         * the next put makes a key.
         */
        fun sealAnswer(failure: Throwable): StoreErrorCode = commonAnswer(said(failure))

        private fun commonAnswer(cause: Throwable): StoreErrorCode =
            if (cause is UserNotAuthenticatedException) {
                StoreErrorCode.LOCKED
            } else {
                StoreErrorCode.UNAVAILABLE
            }

        /**
         * `updateAAD` keeps its failure and `doFinal` throws it inside an
         * [IllegalBlockSizeException].
         */
        private fun said(failure: Throwable): Throwable {
            val inner = if (failure is IllegalBlockSizeException) failure.cause else null
            return when (inner) {
                is KeyPermanentlyInvalidatedException, is UserNotAuthenticatedException -> inner
                else -> failure
            }
        }

        private inline fun <T> answering(
            answer: (Throwable) -> StoreErrorCode,
            run: () -> T,
        ): T = try {
            run()
        } catch (e: StoreException) {
            throw e
        } catch (e: Exception) {
            throw StoreException(answer(e))
        }
    }
}
