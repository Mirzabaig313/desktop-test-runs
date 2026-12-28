package dev.framebind.composetwin

import android.annotation.SuppressLint
import android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET
import android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED
import android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED
import android.net.NetworkCapabilities.TRANSPORT_CELLULAR
import android.net.NetworkCapabilities.TRANSPORT_ETHERNET
import android.net.NetworkCapabilities.TRANSPORT_WIFI
import android.os.Build
import android.view.HapticFeedbackConstants

enum class NetworkKind(val word: String) {
    NONE("none"),
    WIFI("Wi-Fi"),
    CELLULAR("cellular"),
    WIRED("wired"),
    OTHER("other"),
}

data class NetworkSummary(val online: Boolean, val metered: Boolean, val kind: NetworkKind)

enum class LifecycleState { ACTIVE, INACTIVE, BACKGROUND }

enum class Access(val word: String) {
    GRANTED("Granted"),
    DENIED("Denied"),
    BLOCKED("Blocked"),
}

object PlatformModel {
    const val LINK = "https://example.com"

    const val SHARE_TEXT = "Shared from the Platform card"

    val HAPTICS = listOf(
        "Tap",
        "Long press",
        "Selection",
        "Toggle on",
        "Toggle off",
        "Confirm",
        "Reject",
        "Threshold",
    )

    const val MAX_PICKED_FILE_BYTES = 33_554_432

    const val OCTET_STREAM = "application/octet-stream"

    val SUM_FIXTURE: ByteArray = intArrayOf(
        0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF,
        0x46, 0x72, 0x61, 0x6D, 0x65, 0x62, 0x69, 0x6E, 0x64,
    ).map { it.toByte() }.toByteArray()

    const val SUM_FIXTURE_VALUE = 1_669L

    val NO_NETWORK = NetworkSummary(online = false, metered = false, kind = NetworkKind.NONE)

    fun addToSum(sum: Int, bytes: ByteArray, count: Int): Int {
        var total = sum
        for (i in 0 until count) total += bytes[i].toInt() and 0xFF
        return total
    }

    fun sumLine(sum: Int): String = "Sum: ${sum.toUInt()}"

    const val MAX_TYPE_BYTES = 127

    const val NO_NAME = "(no name)"

    private const val TYPE_PUNCTUATION = "!#$%&'+-.^_`|~"

    fun fileType(raw: String?): String {
        if (raw == null) return OCTET_STREAM
        val lower = buildString(raw.length) {
            for (c in raw) append(if (c in 'A'..'Z') c + ('a' - 'A') else c)
        }
        if (lower.length > MAX_TYPE_BYTES) return OCTET_STREAM
        val slash = lower.indexOf('/')
        if (slash < 0) return OCTET_STREAM
        val main = lower.substring(0, slash)
        val sub = lower.substring(slash + 1)
        return if (isTypePart(main) && isTypePart(sub)) lower else OCTET_STREAM
    }

    private fun isTypePart(text: String): Boolean =
        text.isNotEmpty() &&
            text.all { it in 'a'..'z' || it in '0'..'9' || it in TYPE_PUNCTUATION }

    fun fileName(raw: String?): String = if (raw.isNullOrEmpty()) NO_NAME else raw

    fun summary(capabilities: Set<Int>, transports: Set<Int>): NetworkSummary {
        val online = NET_CAPABILITY_INTERNET in capabilities &&
            NET_CAPABILITY_VALIDATED in capabilities
        val kind = when {
            TRANSPORT_WIFI in transports -> NetworkKind.WIFI
            TRANSPORT_CELLULAR in transports -> NetworkKind.CELLULAR
            TRANSPORT_ETHERNET in transports -> NetworkKind.WIRED
            else -> NetworkKind.OTHER
        }
        return NetworkSummary(online, NET_CAPABILITY_NOT_METERED !in capabilities, kind)
    }

    val READ_CAPABILITIES =
        intArrayOf(NET_CAPABILITY_INTERNET, NET_CAPABILITY_VALIDATED, NET_CAPABILITY_NOT_METERED)

    val READ_TRANSPORTS = intArrayOf(TRANSPORT_WIFI, TRANSPORT_CELLULAR, TRANSPORT_ETHERNET)

    fun connectivityLine(state: NetworkSummary): String {
        val online = if (state.online) "Online" else "Offline"
        val metered = if (state.metered) "metered" else "not metered"
        return "$online, $metered, ${state.kind.word}"
    }

    @SuppressLint("InlinedApi")
    fun hapticConstant(index: Int, sdk: Int): Int? {
        val newer = sdk >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
        return when (index) {
            0 -> HapticFeedbackConstants.VIRTUAL_KEY
            1 -> HapticFeedbackConstants.LONG_PRESS
            2 -> if (newer) HapticFeedbackConstants.SEGMENT_TICK
            else HapticFeedbackConstants.CLOCK_TICK
            3 -> if (newer) HapticFeedbackConstants.TOGGLE_ON
            else HapticFeedbackConstants.VIRTUAL_KEY
            4 -> if (newer) HapticFeedbackConstants.TOGGLE_OFF
            else HapticFeedbackConstants.VIRTUAL_KEY
            5 -> HapticFeedbackConstants.CONFIRM
            6 -> HapticFeedbackConstants.REJECT
            7 -> if (newer) HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE
            else HapticFeedbackConstants.LONG_PRESS
            else -> null
        }
    }

    fun refusal(before: Boolean, after: Boolean, earlier: Boolean): Access =
        if (!after && (before || earlier)) Access.BLOCKED else Access.DENIED

    fun lifecycleWord(state: LifecycleState): String = when (state) {
        LifecycleState.ACTIVE -> "Active"
        LifecycleState.INACTIVE -> "Inactive"
        LifecycleState.BACKGROUND -> "Background"
    }

    fun hex(argb: Int): String = "#%06X".format(argb and 0xFFFFFF)

    fun versionText(name: String?, build: Long): String = "${name ?: "none"} ($build)"

    fun deviceText(release: String, level: Int, maker: String, model: String): String =
        "Android $release (API $level), $maker $model"
}

class NetworkReports<N : Any> {
    private var reported: N? = null
    private var blocked = false
    private var capabilities: NetworkSummary? = null

    fun capabilitiesChanged(network: N, summary: NetworkSummary): NetworkSummary {
        follow(network)
        capabilities = summary
        return if (blocked) PlatformModel.NO_NETWORK else summary
    }

    fun blockedChanged(network: N, isBlocked: Boolean): NetworkSummary? {
        follow(network)
        blocked = isBlocked
        return if (isBlocked) PlatformModel.NO_NETWORK else capabilities
    }

    fun lost(network: N): NetworkSummary? {
        if (network != reported) return null
        reported = null
        capabilities = null
        blocked = false
        return PlatformModel.NO_NETWORK
    }

    private fun follow(network: N) {
        if (network == reported) return
        reported = network
        capabilities = null
        blocked = false
    }
}
