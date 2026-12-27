package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader

/** The strength a store asks for, as a request carries it. */
@JvmInline
internal value class Switches(private val bits: Int) {
    val needsHardware: Boolean get() = bits and IN_HARDWARE != 0

    /** A switch of a newer version asks for something this half cannot promise. */
    val hasUnknown: Boolean get() = bits and (APP_ONLY or IN_HARDWARE).inv() != 0

    private companion object {
        /** Asks for a store no other app can read. This one always is, so nothing reads it. */
        const val APP_ONLY = 1
        const val IN_HARDWARE = 2
    }
}

/**
 * A request that was in the layout of `plugins/secure-store/wire-vectors.txt`. What it holds is not
 * checked: [refusal] makes the checks that need no store.
 */
internal sealed class StoreRequest {
    /**
     * The secret stays in the call's own payload, from [secretStart] to its end, and is copied only
     * for a put that goes on, so a refused one leaves no copy to wipe.
     */
    class Put(
        val switches: Switches,
        val name: String,
        private val payload: ByteArray,
        private val secretStart: Int,
    ) : StoreRequest() {
        val secretSize: Int get() = payload.size - secretStart

        /**
         * A copy of the secret in an array of [allocate]'s, which the caller zero-fills. The
         * payload itself is zero-filled by the bridge once a cancelled call's `onCall` returned,
         * and the work of that call can still run then.
         */
        fun copySecret(allocate: (Int) -> ByteArray): ByteArray =
            allocate(secretSize).also { payload.copyInto(it, 0, secretStart) }
    }

    class Get(val switches: Switches, val name: String) : StoreRequest()

    class Delete(val name: String) : StoreRequest()

    data object Clear : StoreRequest()

    /** Its switches change nothing here: this half's answer is the same for every strength. */
    data object Security : StoreRequest()

    class Unlock(val switches: Switches) : StoreRequest()

    /** Why the request is refused, or null: the switches, the name, the size, in this order. */
    fun refusal(): StoreErrorCode? = when (this) {
        is Put -> strengthRefusal(switches) ?: nameRefusal(name) ?: sizeRefusal(secretSize)
        is Get -> strengthRefusal(switches) ?: nameRefusal(name)
        is Delete -> nameRefusal(name)
        is Unlock -> strengthRefusal(switches)
        Clear, Security -> null
    }

    companion object {
        /** The version byte that starts every message. */
        const val VERSION = 1

        /**
         * Reads the [payload] of a call of [method] strictly; null when it is not in the layout of
         * the method, or [method] is none.
         */
        fun read(method: Int, payload: ByteArray): StoreRequest? = try {
            val reader = MessageReader(payload)
            if (reader.u8() == VERSION) readFields(method, reader, payload) else null
        } catch (e: DecodeException) {
            null
        }

        private fun readFields(
            method: Int,
            reader: MessageReader,
            payload: ByteArray,
        ): StoreRequest? {
            val request = when (method) {
                SecureStorePlugin.PUT -> return readPut(reader, payload)
                SecureStorePlugin.GET -> Get(Switches(reader.u8()), reader.str())
                SecureStorePlugin.DELETE -> Delete(reader.str())
                SecureStorePlugin.CLEAR -> Clear
                SecureStorePlugin.SECURITY -> Security.also { reader.u8() }
                SecureStorePlugin.UNLOCK -> Unlock(Switches(reader.u8()))
                else -> return null
            }
            reader.finish()
            return request
        }

        /**
         * The secret is the last field, so its length has to be what is left. Read this way
         * instead of with `MessageReader.bytes`, whose copy a refused message would leave behind.
         */
        private fun readPut(reader: MessageReader, payload: ByteArray): StoreRequest? {
            val switches = Switches(reader.u8())
            val name = reader.str()
            val size = reader.u32()
            val start = VERSION_BYTES + SWITCHES_BYTES + LENGTH_BYTES +
                name.toByteArray(Charsets.UTF_8).size + LENGTH_BYTES
            if (size != (payload.size - start).toLong()) return null
            return Put(switches, name, payload, start)
        }

        private fun strengthRefusal(switches: Switches): StoreErrorCode? =
            if (switches.hasUnknown) StoreErrorCode.TOO_WEAK else null

        /** The rule keeps a name off every folder but the store's own. */
        private fun nameRefusal(name: String): StoreErrorCode? {
            val isName = name.length in 1..SecureStorePlugin.MAX_NAME_BYTES &&
                !name.startsWith('.') &&
                name.all { it in 'a'..'z' || it in '0'..'9' || it in NAME_PUNCTUATION }
            return if (isName) null else StoreErrorCode.BAD_NAME
        }

        private fun sizeRefusal(size: Int): StoreErrorCode? = when {
            size == 0 -> StoreErrorCode.EMPTY
            size > SecureStorePlugin.MAX_SECRET_BYTES -> StoreErrorCode.TOO_LARGE
            else -> null
        }

        private const val NAME_PUNCTUATION = "._-"
        private const val VERSION_BYTES = 1
        private const val SWITCHES_BYTES = 1
        private const val LENGTH_BYTES = 4
    }
}
