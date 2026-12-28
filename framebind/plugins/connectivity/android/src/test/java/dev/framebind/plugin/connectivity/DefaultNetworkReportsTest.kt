package dev.framebind.plugin.connectivity

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DefaultNetworkReportsTest {
    private val wifi = ConnectivityState(online = true, metered = false, kind = 1)
    private val cellular = ConnectivityState(online = true, metered = true, kind = 2)
    private val none = ConnectivityModel.NO_NETWORK
    private val reports = DefaultNetworkReports<String>()

    @Test
    fun aLossCountsOnlyForTheLastNetwork() {
        assertEquals(wifi, reports.capabilitiesChanged("a", wifi))
        // a's loss arrives after b's capabilities.
        assertEquals(cellular, reports.capabilitiesChanged("b", cellular))
        assertNull(reports.lost("a"))
        assertEquals(none, reports.lost("b"))
        assertNull(reports.lost("b"))
    }

    @Test
    fun aLossBeforeTheNewNetworkReportsNoNetwork() {
        reports.capabilitiesChanged("a", wifi)
        assertEquals(none, reports.lost("a"))
        assertEquals(cellular, reports.capabilitiesChanged("b", cellular))
    }

    @Test
    fun aBlockedNetworkReportsNoNetwork() {
        reports.capabilitiesChanged("a", wifi)
        assertEquals(none, reports.blockedChanged("a", true))
        assertEquals(none, reports.capabilitiesChanged("a", cellular))
    }

    @Test
    fun anUnblockedNetworkReportsItsCapabilitiesAgain() {
        reports.capabilitiesChanged("a", wifi)
        reports.blockedChanged("a", true)
        assertEquals(wifi, reports.blockedChanged("a", false))
    }

    @Test
    fun aNewNetworkStartsUnblocked() {
        reports.capabilitiesChanged("a", wifi)
        reports.blockedChanged("a", true)
        assertEquals(cellular, reports.capabilitiesChanged("b", cellular))
        assertEquals(none, reports.blockedChanged("c", true))
        assertNull(reports.blockedChanged("c", false))
        assertEquals(wifi, reports.capabilitiesChanged("c", wifi))
    }
}
