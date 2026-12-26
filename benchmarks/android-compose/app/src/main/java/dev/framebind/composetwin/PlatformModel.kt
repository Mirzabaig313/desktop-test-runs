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

/** The kind of the default network, as the connectivity plugin's `NetworkKind`. */
enum class NetworkKind(val word: String) {
    NONE("none"),
    WIFI("Wi-Fi"),
    CELLULAR("cellular"),
    WIRED("wired"),
    OTHER("other"),
}

/** The default network's summary, as the connectivity plugin's `Connectivity`. */
data class NetworkSummary(val online: Boolean, val metered: Boolean, val kind: NetworkKind)

/** The activity's state as the gallery's `Lifecycle` names it. */
enum class LifecycleState { ACTIVE, INACTIVE, BACKGROUND }

/** A runtime permission's state, as the permission base's `PermissionState`. */
enum class Access(val word: String) {
    GRANTED("Granted"),
    DENIED("Denied"),
    BLOCKED("Blocked"),
}

/**
 * The plain parts of the Platform page (`--es open platform`), the twin of the gallery's Platform
 * cards on its Plugins page: the cards' fixed texts, the haptic map, the connectivity summary and
 * the file card's byte sum. Plain Kotlin, so the JVM tests can read it.
 *
 * The byte sum, shared with the gallery's file card and its test: start at 0 and add each byte
 * as an unsigned value (0 to 255), wrapping at 2^32 (Rust's `u32::wrapping_add`), shown as an
 * unsigned decimal. The fixed byte string both tests use is [SUM_FIXTURE]: `00 01 7F 80 FE FF`
 * then the ASCII bytes of `Framebind` (`46 72 61 6D 65 62 69 6E 64`), 15 bytes, whose sum is
 * [SUM_FIXTURE_VALUE], 1669.
 */
object PlatformModel {
    /** The link the Open link button opens, the gallery's. */
    const val LINK = "https://example.com"

    /** The text the Share text button shares, the gallery's. */
    const val SHARE_TEXT = "Shared from the Platform card"

    /** The eight haptic buttons, in the order of core's `Haptic`. */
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

    /** The largest file the File card reads: the file picker's `MAX_PICKED_FILE_BYTES`. */
    const val MAX_PICKED_FILE_BYTES = 33_554_432

    /** The type of a file whose provider gives none, as the file picker's. */
    const val OCTET_STREAM = "application/octet-stream"

    /** The fixed byte string of the sum's tests, here and in the gallery's. */
    val SUM_FIXTURE: ByteArray = intArrayOf(
        0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF,
        0x46, 0x72, 0x61, 0x6D, 0x65, 0x62, 0x69, 0x6E, 0x64,
    ).map { it.toByte() }.toByteArray()

    /** The sum of [SUM_FIXTURE]: 765 for the first six bytes, 904 for `Framebind`. */
    const val SUM_FIXTURE_VALUE = 1_669L

    /** No default network: offline, not metered, kind none. */
    val NO_NETWORK = NetworkSummary(online = false, metered = false, kind = NetworkKind.NONE)

    /**
     * [sum] with the first [count] bytes of [bytes] added, each unsigned, wrapping at 2^32 (an
     * `Int` wraps the same way; read it unsigned).
     */
    fun addToSum(sum: Int, bytes: ByteArray, count: Int): Int {
        var total = sum
        for (i in 0 until count) total += bytes[i].toInt() and 0xFF
        return total
    }

    /** The File card's sum line. */
    fun sumLine(sum: Int): String = "Sum: ${sum.toUInt()}"

    /** The longest type, as the file picker's `MAX_TYPE_BYTES`. */
    const val MAX_TYPE_BYTES = 127

    /** The name a picked file shows when its provider gives none, as the gallery's card. */
    const val NO_NAME = "(no name)"

    /** The type's punctuation the file picker's grammar allows besides letters and digits. */
    private const val TYPE_PUNCTUATION = "!#$%&'+-.^_`|~"

    /**
     * The type a picked file shows, the file picker's `FileTypes.fileType`: the provider's type
     * lower-cased in ASCII, kept when it is `type/subtype` of token characters (no `*`, no
     * parameters) within [MAX_TYPE_BYTES], else [OCTET_STREAM], as for no type at all.
     */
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

    /** The name a picked file shows: the provider's, or [NO_NAME] when it gives none. */
    fun fileName(raw: String?): String = if (raw.isNullOrEmpty()) NO_NAME else raw

    /**
     * The summary of a default network with [capabilities] and [transports], the connectivity
     * plugin's rule: online needs internet and the system's validation; metered is the lack of
     * not-metered; the kind is the first of Wi-Fi, cellular and wired it has, else other.
     */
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

    /** The capabilities [summary] reads. */
    val READ_CAPABILITIES =
        intArrayOf(NET_CAPABILITY_INTERNET, NET_CAPABILITY_VALIDATED, NET_CAPABILITY_NOT_METERED)

    /** The transports [summary] reads. */
    val READ_TRANSPORTS = intArrayOf(TRANSPORT_WIFI, TRANSPORT_CELLULAR, TRANSPORT_ETHERNET)

    /** The Connectivity card's line. */
    fun connectivityLine(state: NetworkSummary): String {
        val online = if (state.online) "Online" else "Offline"
        val metered = if (state.metered) "metered" else "not metered"
        return "$online, $metered, ${state.kind.word}"
    }

    /**
     * The `HapticFeedbackConstants` value of haptic button [index] ([HAPTICS]) on API level
     * [sdk]: the host's map (`PlatformActions.hapticConstant`), a constant newer than [sdk]
     * falling back to the nearest older one. Null for an index outside [HAPTICS].
     */
    // The API 34 constants are inlined at compile time, and each is used only at its level.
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

    /**
     * The state of a refused permission request, the permission base's rule: blocked when the
     * rationale reads false after the request and either read true before it (a second
     * refusal) or the permission was refused [earlier]; any other refusal is denied, so a
     * dismissed first ask (false before and after) is denied. The twin keeps [earlier] in
     * memory only, where the host keeps it across restarts.
     */
    fun refusal(before: Boolean, after: Boolean, earlier: Boolean): Access =
        if (!after && (before || earlier)) Access.BLOCKED else Access.DENIED

    /** The Platform values card's word for the lifecycle. */
    fun lifecycleWord(state: LifecycleState): String = when (state) {
        LifecycleState.ACTIVE -> "Active"
        LifecycleState.INACTIVE -> "Inactive"
        LifecycleState.BACKGROUND -> "Background"
    }

    /** An opaque colour's `#RRGGBB`, its alpha left out. */
    fun hex(argb: Int): String = "#%06X".format(argb and 0xFFFFFF)

    /** The app version line: the version name (none when unset) and the build number. */
    fun versionText(name: String?, build: Long): String = "${name ?: "none"} ($build)"

    /** The device line: the OS, its release and level, the maker and the model. */
    fun deviceText(release: String, level: Int, maker: String, model: String): String =
        "Android $release (API $level), $maker $model"
}

/**
 * What the default network callback reports, the connectivity plugin's `DefaultNetworkReports`
 * rules: a loss counts only for the network last reported (a move from one network to another
 * may report the old one's loss after the new one), and a network blocked for the app reads as
 * no network, as `getActiveNetwork` reads null for it. [N] is `android.net.Network`, compared with
 * `equals` only. Each method returns the summary to show, or null when nothing changes. Main
 * thread only.
 */
class NetworkReports<N : Any> {
    private var reported: N? = null
    private var blocked = false
    private var capabilities: NetworkSummary? = null

    /** `onCapabilitiesChanged`. */
    fun capabilitiesChanged(network: N, summary: NetworkSummary): NetworkSummary {
        follow(network)
        capabilities = summary
        return if (blocked) PlatformModel.NO_NETWORK else summary
    }

    /** `onBlockedStatusChanged`. */
    fun blockedChanged(network: N, isBlocked: Boolean): NetworkSummary? {
        follow(network)
        blocked = isBlocked
        return if (isBlocked) PlatformModel.NO_NETWORK else capabilities
    }

    /** `onLost`. */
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
