package dev.framebind.composetwin

import android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET
import android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED
import android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED
import android.net.NetworkCapabilities.TRANSPORT_CELLULAR
import android.net.NetworkCapabilities.TRANSPORT_ETHERNET
import android.net.NetworkCapabilities.TRANSPORT_VPN
import android.net.NetworkCapabilities.TRANSPORT_WIFI
import android.view.HapticFeedbackConstants
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The Platform page's plain parts: the byte sum, the connectivity summary and the texts. */
class PlatformModelTest {
    @Test
    fun theFixedBytesSumToTheSharedValue() {
        val bytes = PlatformModel.SUM_FIXTURE
        val sum = PlatformModel.addToSum(0, bytes, bytes.size)
        assertEquals(PlatformModel.SUM_FIXTURE_VALUE, sum.toUInt().toLong())
        assertEquals(1_669L, PlatformModel.SUM_FIXTURE_VALUE)
    }

    @Test
    fun bytesAboveSevenBitsCountUnsigned() {
        val sum = PlatformModel.addToSum(0, byteArrayOf(0x80.toByte(), 0xFF.toByte()), 2)
        assertEquals(383, sum)
    }

    @Test
    fun theSumWrapsAtThirtyTwoBits() {
        val sum = PlatformModel.addToSum(0xFFFF_FFFF.toInt(), byteArrayOf(0x02), 1)
        assertEquals(1, sum)
    }

    @Test
    fun twoChunksSumAsTheWhole() {
        val bytes = PlatformModel.SUM_FIXTURE
        val first = PlatformModel.addToSum(0, bytes.copyOfRange(0, 5), 5)
        val rest = bytes.copyOfRange(5, bytes.size)
        assertEquals(
            PlatformModel.addToSum(0, bytes, bytes.size),
            PlatformModel.addToSum(first, rest, rest.size),
        )
    }

    @Test
    fun onlyTheGivenLengthIsSummed() {
        assertEquals(1, PlatformModel.addToSum(0, byteArrayOf(1, 100, 100), 1))
    }

    @Test
    fun theSumShowsAsUnsignedDecimal() {
        assertEquals("Sum: 4294967295", PlatformModel.sumLine(-1))
        assertEquals("Sum: 1669", PlatformModel.sumLine(1_669))
    }

    @Test
    fun onlineNeedsAValidatedNetwork() {
        val wifi = setOf(TRANSPORT_WIFI)
        val internetOnly = PlatformModel.summary(setOf(NET_CAPABILITY_INTERNET), wifi)
        assertEquals(false, internetOnly.online)
        val validated = PlatformModel.summary(
            setOf(NET_CAPABILITY_INTERNET, NET_CAPABILITY_VALIDATED),
            wifi,
        )
        assertEquals(true, validated.online)
    }

    @Test
    fun meteredFollowsNotMetered() {
        assertEquals(true, PlatformModel.summary(emptySet(), setOf(TRANSPORT_CELLULAR)).metered)
        val unmetered = PlatformModel.summary(setOf(NET_CAPABILITY_NOT_METERED), emptySet())
        assertEquals(false, unmetered.metered)
    }

    @Test
    fun kindsMapFromTransports() {
        fun kind(vararg transports: Int) =
            PlatformModel.summary(emptySet(), transports.toSet()).kind
        assertEquals(NetworkKind.WIFI, kind(TRANSPORT_WIFI))
        assertEquals(NetworkKind.CELLULAR, kind(TRANSPORT_CELLULAR))
        assertEquals(NetworkKind.WIRED, kind(TRANSPORT_ETHERNET))
        assertEquals(NetworkKind.OTHER, kind(TRANSPORT_VPN))
        assertEquals(NetworkKind.WIFI, kind(TRANSPORT_VPN, TRANSPORT_WIFI))
        assertEquals(NetworkKind.NONE, PlatformModel.NO_NETWORK.kind)
    }

    @Test
    fun theConnectivityLineNamesEachPart() {
        val online = NetworkSummary(online = true, metered = false, kind = NetworkKind.WIFI)
        assertEquals("Online, not metered, Wi-Fi", PlatformModel.connectivityLine(online))
        assertEquals(
            "Offline, not metered, none",
            PlatformModel.connectivityLine(PlatformModel.NO_NETWORK),
        )
        val cell = NetworkSummary(online = true, metered = true, kind = NetworkKind.CELLULAR)
        assertEquals("Online, metered, cellular", PlatformModel.connectivityLine(cell))
    }

    @Test
    fun aLossCountsOnlyForTheNetworkReported() {
        val reports = NetworkReports<String>()
        val wifi = NetworkSummary(true, false, NetworkKind.WIFI)
        val cell = NetworkSummary(true, true, NetworkKind.CELLULAR)
        assertEquals(wifi, reports.capabilitiesChanged("wifi", wifi))
        assertEquals(cell, reports.capabilitiesChanged("cell", cell))
        assertNull(reports.lost("wifi"))
        assertEquals(PlatformModel.NO_NETWORK, reports.lost("cell"))
    }

    @Test
    fun aNewNetworkStartsUnblocked() {
        val reports = NetworkReports<String>()
        val wifi = NetworkSummary(true, false, NetworkKind.WIFI)
        val cell = NetworkSummary(true, true, NetworkKind.CELLULAR)
        reports.capabilitiesChanged("wifi", wifi)
        reports.blockedChanged("wifi", true)
        assertEquals(cell, reports.capabilitiesChanged("cell", cell))
    }

    @Test
    fun aBlockedNetworkReadsAsNone() {
        val reports = NetworkReports<String>()
        val wifi = NetworkSummary(true, false, NetworkKind.WIFI)
        reports.capabilitiesChanged("wifi", wifi)
        assertEquals(PlatformModel.NO_NETWORK, reports.blockedChanged("wifi", true))
        assertEquals(PlatformModel.NO_NETWORK, reports.capabilitiesChanged("wifi", wifi))
        assertEquals(wifi, reports.blockedChanged("wifi", false))
    }

    @Test
    fun eachHapticButtonHasTheHostsConstant() {
        val new = 34
        val old = 33
        assertEquals(8, PlatformModel.HAPTICS.size)
        fun constant(label: String, sdk: Int) =
            PlatformModel.hapticConstant(PlatformModel.HAPTICS.indexOf(label), sdk)
        assertEquals(HapticFeedbackConstants.VIRTUAL_KEY, constant("Tap", new))
        assertEquals(HapticFeedbackConstants.LONG_PRESS, constant("Long press", new))
        assertEquals(HapticFeedbackConstants.SEGMENT_TICK, constant("Selection", new))
        assertEquals(HapticFeedbackConstants.CLOCK_TICK, constant("Selection", old))
        assertEquals(HapticFeedbackConstants.TOGGLE_ON, constant("Toggle on", new))
        assertEquals(HapticFeedbackConstants.VIRTUAL_KEY, constant("Toggle on", old))
        assertEquals(HapticFeedbackConstants.TOGGLE_OFF, constant("Toggle off", new))
        assertEquals(HapticFeedbackConstants.VIRTUAL_KEY, constant("Toggle off", old))
        assertEquals(HapticFeedbackConstants.CONFIRM, constant("Confirm", old))
        assertEquals(HapticFeedbackConstants.REJECT, constant("Reject", old))
        assertEquals(
            HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE,
            constant("Threshold", new),
        )
        assertEquals(HapticFeedbackConstants.LONG_PRESS, constant("Threshold", old))
    }

    @Test
    fun aRefusalIsBlockedOnlyWithoutTheRationaleAfter() {
        fun refusal(before: Boolean, after: Boolean, earlier: Boolean) =
            PlatformModel.refusal(before, after, earlier)
        // A first refusal: the rationale turns true.
        assertEquals(Access.DENIED, refusal(before = false, after = true, earlier = false))
        // A dismissed first ask: false before and after.
        assertEquals(Access.DENIED, refusal(before = false, after = false, earlier = false))
        // A second refusal: true before, false after.
        assertEquals(Access.BLOCKED, refusal(before = true, after = false, earlier = false))
        // An earlier refusal in this process, and no dialog now.
        assertEquals(Access.BLOCKED, refusal(before = false, after = false, earlier = true))
        assertEquals(Access.DENIED, refusal(before = true, after = true, earlier = true))
    }

    @Test
    fun theValueTextsAreTheCardsTexts() {
        assertEquals("Active", PlatformModel.lifecycleWord(LifecycleState.ACTIVE))
        assertEquals("Inactive", PlatformModel.lifecycleWord(LifecycleState.INACTIVE))
        assertEquals("Background", PlatformModel.lifecycleWord(LifecycleState.BACKGROUND))
        assertEquals("#1A2B3C", PlatformModel.hex(0xFF1A2B3C.toInt()))
        assertEquals("#00000F", PlatformModel.hex(0x0000000F))
        assertEquals("0.1.0 (1)", PlatformModel.versionText("0.1.0", 1L))
        assertEquals("none (7)", PlatformModel.versionText(null, 7L))
        assertEquals(
            "Android 16 (API 36), Xiaomi 2509FPN0BC",
            PlatformModel.deviceText("16", 36, "Xiaomi", "2509FPN0BC"),
        )
    }

    @Test
    fun aFileTypeFallsBackToOctetStream() {
        assertEquals("application/octet-stream", PlatformModel.fileType(null))
        assertEquals("image/png", PlatformModel.fileType("image/png"))
    }

    @Test
    fun aFileTypeFollowsThePickersGrammar() {
        val octet = "application/octet-stream"
        assertEquals("image/png", PlatformModel.fileType("Image/PNG"))
        assertEquals("application/vnd.ms-excel", PlatformModel.fileType("application/vnd.ms-excel"))
        assertEquals(octet, PlatformModel.fileType("image/*"))
        assertEquals(octet, PlatformModel.fileType("*/*"))
        assertEquals(octet, PlatformModel.fileType("text/plain; charset=utf-8"))
        assertEquals(octet, PlatformModel.fileType("plain"))
        assertEquals(octet, PlatformModel.fileType("/png"))
        assertEquals(octet, PlatformModel.fileType("image/"))
        assertEquals(octet, PlatformModel.fileType("image/" + "a".repeat(122)))
        assertEquals("image/" + "a".repeat(121), PlatformModel.fileType("image/" + "a".repeat(121)))
    }

    @Test
    fun aMissingNameShowsNoName() {
        assertEquals("(no name)", PlatformModel.fileName(null))
        assertEquals("(no name)", PlatformModel.fileName(""))
        assertEquals("a.txt", PlatformModel.fileName("a.txt"))
    }

    @Test
    fun theCapIsThePluginsCap() {
        assertEquals(33_554_432, PlatformModel.MAX_PICKED_FILE_BYTES)
    }
}
