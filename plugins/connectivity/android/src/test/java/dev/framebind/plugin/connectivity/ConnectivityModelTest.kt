package dev.framebind.plugin.connectivity

import android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET
import android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED
import android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED
import android.net.NetworkCapabilities.TRANSPORT_BLUETOOTH
import android.net.NetworkCapabilities.TRANSPORT_CELLULAR
import android.net.NetworkCapabilities.TRANSPORT_ETHERNET
import android.net.NetworkCapabilities.TRANSPORT_VPN
import android.net.NetworkCapabilities.TRANSPORT_WIFI
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The summary of a default network from its capability and transport numbers (the platform's
 * constants, which compile to plain numbers, so the model runs on the JVM).
 */
class ConnectivityModelTest {
    private val unmetered = setOf(NET_CAPABILITY_NOT_METERED)

    @Test
    fun onlineNeedsAValidatedNetwork() {
        val both = setOf(NET_CAPABILITY_INTERNET, NET_CAPABILITY_VALIDATED)
        assertTrue(ConnectivityModel.summary(both, setOf(TRANSPORT_WIFI)).online)
        // A captive portal: internet claimed, never validated.
        val internetOnly = setOf(NET_CAPABILITY_INTERNET)
        assertFalse(ConnectivityModel.summary(internetOnly, setOf(TRANSPORT_WIFI)).online)
        val validatedOnly = setOf(NET_CAPABILITY_VALIDATED)
        assertFalse(ConnectivityModel.summary(validatedOnly, setOf(TRANSPORT_WIFI)).online)
        assertFalse(ConnectivityModel.summary(emptySet(), setOf(TRANSPORT_WIFI)).online)
    }

    @Test
    fun meteredFollowsNotMetered() {
        assertFalse(ConnectivityModel.summary(unmetered, setOf(TRANSPORT_WIFI)).metered)
        assertTrue(ConnectivityModel.summary(emptySet(), setOf(TRANSPORT_WIFI)).metered)
        val online = setOf(NET_CAPABILITY_INTERNET, NET_CAPABILITY_VALIDATED)
        assertTrue(ConnectivityModel.summary(online, setOf(TRANSPORT_CELLULAR)).metered)
        val paid = setOf(TRANSPORT_CELLULAR)
        assertFalse(ConnectivityModel.summary(online + unmetered, paid).metered)
        // No default network: nothing is metered.
        assertFalse(ConnectivityModel.NO_NETWORK.metered)
    }

    @Test
    fun kindsMapFromTransports() {
        assertEquals(ConnectivityModel.KIND_WIFI, kindOf(TRANSPORT_WIFI))
        assertEquals(ConnectivityModel.KIND_CELLULAR, kindOf(TRANSPORT_CELLULAR))
        assertEquals(ConnectivityModel.KIND_WIRED, kindOf(TRANSPORT_ETHERNET))
        assertEquals(ConnectivityModel.KIND_OTHER, kindOf(TRANSPORT_BLUETOOTH))
        assertEquals(ConnectivityModel.KIND_OTHER, kindOf(TRANSPORT_VPN))
        assertEquals(ConnectivityModel.KIND_OTHER, kindOf())
        // A VPN over Wi-Fi reports both: the carrying network names the kind.
        assertEquals(ConnectivityModel.KIND_WIFI, kindOf(TRANSPORT_VPN, TRANSPORT_WIFI))
        assertEquals(ConnectivityModel.KIND_CELLULAR, kindOf(TRANSPORT_VPN, TRANSPORT_CELLULAR))
        assertEquals(ConnectivityModel.KIND_NONE, ConnectivityModel.NO_NETWORK.kind)
        assertFalse(ConnectivityModel.NO_NETWORK.online)
    }

    @Test
    fun theKindNumbersAreThoseOfTheWire() {
        assertEquals(0, ConnectivityModel.KIND_NONE)
        assertEquals(1, ConnectivityModel.KIND_WIFI)
        assertEquals(2, ConnectivityModel.KIND_CELLULAR)
        assertEquals(3, ConnectivityModel.KIND_WIRED)
        assertEquals(4, ConnectivityModel.KIND_OTHER)
    }

    private fun kindOf(vararg transports: Int): Int =
        ConnectivityModel.summary(emptySet(), transports.toSet()).kind
}
