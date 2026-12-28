package dev.framebind.plugin.connectivity

import android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET
import android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED
import android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED
import android.net.NetworkCapabilities.TRANSPORT_CELLULAR
import android.net.NetworkCapabilities.TRANSPORT_ETHERNET
import android.net.NetworkCapabilities.TRANSPORT_WIFI
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.MessageWriter

/** The default network's summary, without a network name or identifier. */
internal data class ConnectivityState(val online: Boolean, val metered: Boolean, val kind: Int)

/** The plugin's decisions and wire format, in plain Kotlin so that JVM tests run them. */
internal object ConnectivityModel {
    const val STATE = 1

    const val EVENT_CHANGED = 1

    const val KIND_NONE = 0
    const val KIND_WIFI = 1
    const val KIND_CELLULAR = 2
    const val KIND_WIRED = 3
    const val KIND_OTHER = 4

    const val MAX_MESSAGE_BYTES = 64

    val NO_NETWORK = ConnectivityState(online = false, metered = false, kind = KIND_NONE)

    /**
     * Online needs both internet and validation, so a captive portal is offline. With several
     * transports (a VPN over Wi-Fi) the first of Wi-Fi, cellular and wired names the kind. A
     * network reporting only `TRANSPORT_VPN` is "other".
     */
    fun summary(capabilities: Set<Int>, transports: Set<Int>): ConnectivityState {
        val online = NET_CAPABILITY_INTERNET in capabilities &&
            NET_CAPABILITY_VALIDATED in capabilities
        val kind = when {
            TRANSPORT_WIFI in transports -> KIND_WIFI
            TRANSPORT_CELLULAR in transports -> KIND_CELLULAR
            TRANSPORT_ETHERNET in transports -> KIND_WIRED
            else -> KIND_OTHER
        }
        return ConnectivityState(online, NET_CAPABILITY_NOT_METERED !in capabilities, kind)
    }

    val READ_CAPABILITIES =
        intArrayOf(NET_CAPABILITY_INTERNET, NET_CAPABILITY_VALIDATED, NET_CAPABILITY_NOT_METERED)

    val READ_TRANSPORTS = intArrayOf(TRANSPORT_WIFI, TRANSPORT_CELLULAR, TRANSPORT_ETHERNET)

    /**
     * A `state` request has an empty payload. @throws dev.framebind.host.plugin.DecodeException if
     * not.
     */
    fun readStateRequest(payload: ByteArray) = MessageReader(payload).finish()

    /** bool online, bool metered, u8 kind. */
    fun write(state: ConnectivityState): ByteArray =
        MessageWriter().bool(state.online).bool(state.metered).u8(state.kind).finish()
}
