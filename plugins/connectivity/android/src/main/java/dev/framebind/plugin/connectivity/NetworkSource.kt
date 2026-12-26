package dev.framebind.plugin.connectivity

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper

/**
 * Where the plugin reads the default network: the platform's `ConnectivityManager` on a phone,
 * a fake in the JVM tests. Main thread only, every method and every callback.
 */
internal interface NetworkSource {
    /** The default network's summary now; [ConnectivityModel.NO_NETWORK] when there is none. */
    fun current(): ConnectivityState

    /** Starts reporting each change of the default network to [onChange]. */
    fun register(onChange: (ConnectivityState) -> Unit)

    /** Stops the reports [register] started. */
    fun unregister()
}

/**
 * The phone's default network through `ConnectivityManager`; both reads need
 * `ACCESS_NETWORK_STATE`, which the module's manifest declares. Each read is a short binder call,
 * which is why the plugin runs on the main thread. The callback runs on the main thread too, so
 * the plugin's state needs no lock.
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

/**
 * Passes the default network callback's reports through [DefaultNetworkReports], which decides
 * what reaches [onChange]: a loss only for the network last reported, and a network blocked for
 * the app as no network.
 */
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

/** The summary of [capabilities], or [ConnectivityModel.NO_NETWORK] when there are none. */
private fun summaryOf(capabilities: NetworkCapabilities?): ConnectivityState {
    if (capabilities == null) return ConnectivityModel.NO_NETWORK
    val held = ConnectivityModel.READ_CAPABILITIES.filter { capabilities.hasCapability(it) }
    val transports = ConnectivityModel.READ_TRANSPORTS.filter { capabilities.hasTransport(it) }
    return ConnectivityModel.summary(held.toSet(), transports.toSet())
}
