package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader

@JvmInline
internal value class Switches(private val bits: Int) {
    val needsHardware: Boolean get() = bits and IN_HARDWARE != 0

    /** A newer version's switch asks for something this half cannot promise. */
    val hasUnknown: Boolean get() = bits and (APP_ONLY or IN_HARDWARE).inv() != 0

    private companion object {
        /** Always true here, so nothing reads it. */
        const val APP_ONLY = 1
        const val IN_HARDWARE = 2
    }
}

/** A decoded request. [refusal] checks its contents. */
internal sealed class StoreRequest {
    /** The secret stays in the payload until a put goes on, so a refused one leaves no copy. */
    class Put(
        val switches: Switches,
        val name: String,
        private val payload: ByteArray,
        private val secretStart: Int,
    ) : StoreRequest() {
        val secretSize: Int get() = payload.size - secretStart

        /**
         * The caller zero-fills the copy. The bridge zero-fills the payload of a cancelled call
         * while its work may still run, hence the copy.
         */
        fun copySecret(allocate: (Int) -> ByteArray): ByteArray =
            allocate(secretSize).also { payload.copyInto(it, 0, secretStart) }
    }

    class Get(val switches: Switches, val name: String) : StoreRequest()

    class Delete(val name: String) : StoreRequest()

    data object Clear : StoreRequest()

    /** The answer here is the same for every strength. */
    data object Security : StoreRequest()

    class Unlock(val switches: Switches) : StoreRequest()

    /** Checked in this order: switches, name, size. */
    fun refusal(): StoreErrorCode? = when (this) {
        is Put -> strengthRefusal(switches) ?: nameRefusal(name) ?: sizeRefusal(secretSize)
        is Get -> strengthRefusal(switches) ?: nameRefusal(name)
        is Delete -> nameRefusal(name)
        is Unlock -> strengthRefusal(switches)
        Clear, Security -> null
    }

    companion object {
        const val VERSION = 1

        /** Null if the payload is not the method's layout. */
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
         * Not `MessageReader.bytes`, whose copy a refused message would leave behind. The secret is
         * the last field.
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

        /** Keeps a name from leaving the store's folder. */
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
