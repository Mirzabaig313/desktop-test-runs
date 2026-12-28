package dev.framebind.plugin.securestore

import android.content.Context

internal class LabStore(context: Context) {
    private val store = storeOf(context)

    fun put(name: String, value: ByteArray, isInHardware: Boolean = false): String = said {
        store.put(name, value, switches(isInHardware)) { true }
        DONE
    }

    fun get(name: String, isInHardware: Boolean = false): String = said {
        val secret = store.get(name, switches(isInHardware)) ?: return@said NONE
        val first = secret.firstOrNull()
        if (first != null && secret.all { it == first }) wholeOf(first, secret.size) else MIXED
    }

    fun clear(): String = said {
        store.clear()
        DONE
    }

    fun holder(): String = said { store.security().name }

    private fun switches(isInHardware: Boolean) = Switches(if (isInHardware) IN_HARDWARE else 0)

    private fun said(call: () -> String): String = try {
        call()
    } catch (e: StoreException) {
        e.code.name
    }

    companion object {
        const val DONE = "DONE"
        const val NONE = "NONE"

        /** A secret that no put stored whole. */
        const val MIXED = "MIXED"
        private const val IN_HARDWARE = 2

        /** Every byte says which put made it. */
        fun valueOf(seed: Int, size: Int) = ByteArray(size) { seed.toByte() }

        fun whole(seed: Int, size: Int) = wholeOf(seed.toByte(), size)

        private fun wholeOf(byte: Byte, size: Int) = "WHOLE $byte of $size"
    }
}
