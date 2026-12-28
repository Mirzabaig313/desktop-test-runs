package dev.framebind.plugin.connectivity

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper

/** The platform's default network, or a fake in tests. Main thread only, callbacks included. */
internal interface NetworkSource {
    fun current(): ConnectivityState

    fun register(onChange: (ConnectivityState) -> Unit)

    fun unregister()
}

/**
 * Each read is a short binder call, so it is made on the main thread. Needs `ACCESS_NETWORK_STATE`.
 */
internal class AndroidNetworkSource(context: Context) : NetworkSource {
    private val manager: ConnectivityManager =
        checkNotNull(context.getSystemService(ConnectivityManager::class.java)) {
            "no connectivity service"
        }
    private val mainThread = Handler(Looper.getMainLooper())
    private var callback: DefaultNetworkCallback? = null

    override fun current(): ConnectivityState =
        summaryOf(manager.activeNetwork?.let { manager.getNetworkCapabilities(it) })

    override fun register(onChange: (ConnectivityState) -> Unit) {
        val next = DefaultNetworkCallback(onChange)
        manager.registerDefaultNetworkCallback(next, mainThread)
        callback = next
    }

    override fun unregister() {
        val current = callback ?: return
        callback = null
        manager.unregisterNetworkCallback(current)
    }
}

private class DefaultNetworkCallback(
    private val onChange: (ConnectivityState) -> Unit,
) : ConnectivityManager.NetworkCallback() {
    private val reports = DefaultNetworkReports<Network>()

    override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
        onChange(reports.capabilitiesChanged(network, summaryOf(capabilities)))
    }

    override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
        reports.blockedChanged(network, blocked)?.let(onChange)
    }

    override fun onLost(network: Network) {
        reports.lost(network)?.let(onChange)
    }
}

private fun summaryOf(capabilities: NetworkCapabilities?): ConnectivityState {
    if (capabilities == null) return ConnectivityModel.NO_NETWORK
    val held = ConnectivityModel.READ_CAPABILITIES.filter { capabilities.hasCapability(it) }
    val transports = ConnectivityModel.READ_TRANSPORTS.filter { capabilities.hasTransport(it) }
    return ConnectivityModel.summary(held.toSet(), transports.toSet())
}
