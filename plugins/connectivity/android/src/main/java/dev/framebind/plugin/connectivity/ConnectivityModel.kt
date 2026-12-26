package dev.framebind.plugin.connectivity

import android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET
import android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED
import android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED
import android.net.NetworkCapabilities.TRANSPORT_CELLULAR
import android.net.NetworkCapabilities.TRANSPORT_ETHERNET
import android.net.NetworkCapabilities.TRANSPORT_WIFI
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.MessageWriter

/**
 * The summary of the default network, as the wire carries it: `online`, `metered` and a kind
 * ([ConnectivityModel.KIND_NONE] to [ConnectivityModel.KIND_OTHER]). It holds no network name or
 * identifier.
 */
internal data class ConnectivityState(val online: Boolean, val metered: Boolean, val kind: Int)

/**
 * The plugin's decisions and wire, in plain Kotlin so the JVM tests run them: the summary of a
 * network from its capability and transport numbers (`NetworkCapabilities`' constants compile to
 * plain numbers, so no Android object is needed), the `state` request's check and the three-byte
 * reply and event (`plugins/connectivity/wire-vectors.txt` holds both halves to one layout).
 */
internal object ConnectivityModel {
    /** Method `state`: no payload; its reply is the current [ConnectivityState]. */
    const val STATE = 1

    /** Event `changed`: the default network's [ConnectivityState], the layout of the reply. */
    const val EVENT_CHANGED = 1

    const val KIND_NONE = 0
    const val KIND_WIFI = 1
    const val KIND_CELLULAR = 2
    const val KIND_WIRED = 3
    const val KIND_OTHER = 4

    /** The largest message of the channel, the Rust `Channel::max_message`. */
    const val MAX_MESSAGE_BYTES = 64

    /** No default network: offline, not metered, kind none. */
    val NO_NETWORK = ConnectivityState(online = false, metered = false, kind = KIND_NONE)

    /**
     * The summary of a default network that has [capabilities] and [transports]. Online needs
     * both internet and the system's validation, so a captive portal reads offline. A network
     * with several transports (a VPN over Wi-Fi) takes the first of Wi-Fi, cellular and wired
     * it has, else other: a network reported with `TRANSPORT_VPN` alone reads other.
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

    /** The capabilities [summary] reads, for the platform half to ask about one by one. */
    val READ_CAPABILITIES =
        intArrayOf(NET_CAPABILITY_INTERNET, NET_CAPABILITY_VALIDATED, NET_CAPABILITY_NOT_METERED)

    /** The transports [summary] reads. */
    val READ_TRANSPORTS = intArrayOf(TRANSPORT_WIFI, TRANSPORT_CELLULAR, TRANSPORT_ETHERNET)

    /**
     * Checks a `state` request's payload, which is empty.
     *
     * @throws dev.framebind.host.plugin.DecodeException when it is not.
     */
    fun readStateRequest(payload: ByteArray) = MessageReader(payload).finish()

    /** The `state` reply and the `changed` event: bool online, bool metered, u8 kind. */
    fun write(state: ConnectivityState): ByteArray =
        MessageWriter().bool(state.online).bool(state.metered).u8(state.kind).finish()
}
