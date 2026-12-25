package dev.framebind.plugin.connectivity

/**
 * What the default network callback reports, decided from its three callbacks in plain Kotlin so
 * the JVM tests run it. [N] is the platform's network handle (`android.net.Network`), compared
 * with `equals` only. Each method returns the summary to report, or null when nothing changes.
 * Main thread only, as the callback.
 *
 * Two rules:
 * - When the default network moves from one network to another, the loss of the old one may
 *   arrive after the new one's capabilities, so a loss counts only for the network last
 *   reported.
 * - A network Android blocks for the app (data saver, a background data restriction) reports as
 *   no network, as `ConnectivityManager.getActiveNetwork` reads null for it, so `state` and the
 *   events agree. An unblocked network reports its last capabilities again. A new network
 *   starts unblocked until Android says otherwise.
 */
internal class DefaultNetworkReports<N : Any> {
    private var reported: N? = null
    private var blocked = false

    /** The last capabilities of [reported]; null before the first. */
    private var capabilities: ConnectivityState? = null

    /** `onCapabilitiesChanged`: [network]'s capabilities read as [summary]. */
    fun capabilitiesChanged(network: N, summary: ConnectivityState): ConnectivityState {
        follow(network)
        capabilities = summary
        return if (blocked) ConnectivityModel.NO_NETWORK else summary
    }

    /** `onBlockedStatusChanged`: [network] is blocked for the app, or no longer. */
    fun blockedChanged(network: N, isBlocked: Boolean): ConnectivityState? {
        follow(network)
        blocked = isBlocked
        return if (isBlocked) ConnectivityModel.NO_NETWORK else capabilities
    }

    /** `onLost`: [network] is gone. */
    fun lost(network: N): ConnectivityState? {
        if (network != reported) return null
        reported = null
        capabilities = null
        blocked = false
        return ConnectivityModel.NO_NETWORK
    }

    /** Makes [network] the one reported; a new one starts unblocked with no capabilities. */
    private fun follow(network: N) {
        if (network == reported) return
        reported = network
        capabilities = null
        blocked = false
    }
}
