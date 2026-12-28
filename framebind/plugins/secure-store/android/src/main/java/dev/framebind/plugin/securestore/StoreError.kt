package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.PluginCall

/**
 * Error codes shared with the other platform halves. Messages are fixed, with no name, secret byte
 * or system text. This half never answers [TOO_WEAK] for `app_only`, nor [NOT_SIGNED], [REFUSED] or
 * [TIMED_OUT].
 */
internal enum class StoreErrorCode(val code: Int, val message: String) {
    BAD_NAME(1, "the name of the secret is refused"),
    EMPTY(2, "the secret is empty"),
    TOO_LARGE(3, "the secret is too large"),
    FULL(4, "the secure store is full"),
    KEY_LOST(5, "the key of the stored secret is gone"),
    CORRUPT(6, "the stored secret is damaged"),
    UNAVAILABLE(7, "the secure store is not available"),
    IO(8, "the secure store could not be read or written"),
    NOT_SIGNED(9, "the app is not signed with a provisioning profile, so it has no keychain"),
    TOO_WEAK(10, "the protection is weaker than the app asked for"),
    NO_HARDWARE(11, "no hardware of this device can hold the key"),
    LOCKED(12, "the secure store is locked"),
    REFUSED(13, "the user did not unlock the secure store"),
    UNKNOWN_VERSION(14, "a newer version of the app stored the secret"),
    BUSY(15, "an earlier call of the secure store still runs"),
    TIMED_OUT(16, "the secure store did not answer in time"),
    CANCELLED(17, "the call of the secure store was cancelled"),
    ;

    fun answer(call: PluginCall) = call.error(code, message)
}

/**
 * Only the code: no message, cause or stack trace, since a system exception can name a key or path.
 */
internal class StoreException(val code: StoreErrorCode) : Exception(null, null, false, false)
