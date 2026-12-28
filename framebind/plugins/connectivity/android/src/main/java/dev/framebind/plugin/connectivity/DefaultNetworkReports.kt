package dev.framebind.plugin.connectivity

/**
 * Turns the default network callback's reports into summaries. A method returns null when there is
 * nothing to report. Main thread only.
 *
 * The old network's loss may arrive after the new one's capabilities, so only the loss of the last
 * reported network counts. A network blocked for the app (data saver, a background restriction)
 * reads as no network, as `getActiveNetwork` does.
 */
internal class DefaultNetworkReports<N : Any> {
    private var reported: N? = null
    private var blocked = false

    private var capabilities: ConnectivityState? = null

    fun capabilitiesChanged(network: N, summary: ConnectivityState): ConnectivityState {
        follow(network)
        capabilities = summary
        return if (blocked) ConnectivityModel.NO_NETWORK else summary
    }

    fun blockedChanged(network: N, isBlocked: Boolean): ConnectivityState? {
        follow(network)
        blocked = isBlocked
        return if (isBlocked) ConnectivityModel.NO_NETWORK else capabilities
    }

    fun lost(network: N): ConnectivityState? {
        if (network != reported) return null
        reported = null
        capabilities = null
        blocked = false
        return ConnectivityModel.NO_NETWORK
    }

    private fun follow(network: N) {
        if (network == reported) return
        reported = network
        capabilities = null
        blocked = false
    }
}
