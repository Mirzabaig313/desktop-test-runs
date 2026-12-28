package dev.framebind.host

import android.annotation.SuppressLint
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.view.HapticFeedbackConstants
import android.view.View

/**
 * Opens links and settings, shares text and plays haptics for the UI. Core has checked each
 * request, and this side checks it again. A start that fails ends with the refusal feedback
 * ([refuse]).
 *
 * A link or a text is a `String`, which cannot be wiped, so none is kept in a field.
 */
internal object PlatformActions {
    /** The twin of core's `URL_SCHEMES`. */
    val URL_SCHEMES = listOf("https", "http", "mailto", "tel")

    fun opens(url: String?): Boolean {
        if (url == null) return false
        val colon = url.indexOf(':')
        return colon > 0 && url.substring(0, colon) in URL_SCHEMES
    }

    fun shares(text: String?): Boolean = !text.isNullOrEmpty()

    /**
     * Android starts no activity for an app in the background, so such a request is dropped once
     * the activity is stopped. The others run.
     */
    fun runs(kind: Int, started: Boolean): Boolean = started || kind !in STARTS

    private val STARTS = setOf(
        HostActivity.REQUEST_OPEN_URL,
        HostActivity.REQUEST_SHARE_TEXT,
        HostActivity.REQUEST_OPEN_APP_SETTINGS,
    )

    /**
     * The `HapticFeedbackConstants` value for [kind] at API level [sdk], with an older one where
     * the best is newer. Null for an unknown kind.
     */
    // The API 34 constants are inlined at compile time and used only at that level.
    @SuppressLint("InlinedApi")
    fun hapticConstant(kind: Long, sdk: Int): Int? {
        val newer = sdk >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
        return when (kind) {
            HostActivity.HAPTIC_TAP.toLong() -> HapticFeedbackConstants.VIRTUAL_KEY
            HostActivity.HAPTIC_LONG_PRESS.toLong() -> HapticFeedbackConstants.LONG_PRESS
            HostActivity.HAPTIC_SELECTION.toLong() ->
                if (newer) HapticFeedbackConstants.SEGMENT_TICK
                else HapticFeedbackConstants.CLOCK_TICK
            HostActivity.HAPTIC_TOGGLE_ON.toLong() ->
                if (newer) HapticFeedbackConstants.TOGGLE_ON
                else HapticFeedbackConstants.VIRTUAL_KEY
            HostActivity.HAPTIC_TOGGLE_OFF.toLong() ->
                if (newer) HapticFeedbackConstants.TOGGLE_OFF
                else HapticFeedbackConstants.VIRTUAL_KEY
            HostActivity.HAPTIC_CONFIRM.toLong() -> HapticFeedbackConstants.CONFIRM
            HostActivity.HAPTIC_REJECT.toLong() -> HapticFeedbackConstants.REJECT
            HostActivity.HAPTIC_THRESHOLD.toLong() ->
                if (newer) HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE
                else HapticFeedbackConstants.LONG_PRESS
            else -> null
        }
    }

    /** Runs [refused] when no app takes the start or the system forbids it. */
    fun startOrRefuse(start: () -> Unit, refused: () -> Unit) {
        try {
            start()
        } catch (_: ActivityNotFoundException) {
            refused()
        } catch (_: SecurityException) {
            refused()
        }
    }

    /**
     * Only apps that accept `CATEGORY_BROWSABLE`, and so promise to be safe to open from a browser,
     * receive the link.
     */
    fun openUrl(activity: Activity, view: View, url: String?) {
        if (url == null || !opens(url)) return
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url))
            .addCategory(Intent.CATEGORY_BROWSABLE)
        startOrRefuse({ activity.startActivity(intent) }) { refuse(view) }
    }

    fun shareText(activity: Activity, view: View, text: String?) {
        if (!shares(text)) return
        val send = Intent(Intent.ACTION_SEND)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT, text)
        val chooser = Intent.createChooser(send, null)
        startOrRefuse({ activity.startActivity(chooser) }) { refuse(view) }
    }

    /** Opens the app's page in the system settings, where the user changes its permissions. */
    fun openAppSettings(activity: Activity, view: View) {
        val intent = Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", activity.packageName, null),
        )
        startOrRefuse({ activity.startActivity(intent) }) { refuse(view) }
    }

    /** Follows the system's touch feedback setting. An unknown kind plays nothing. */
    fun haptic(view: View, kind: Long) {
        val constant = hapticConstant(kind, Build.VERSION.SDK_INT) ?: return
        view.performHapticFeedback(constant)
    }

    /**
     * A buzz and the "invalid key" click, each under its own system setting. For a paste or a copy
     * that is refused, and for a start that no app took.
     */
    fun refuse(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.REJECT)
        view.context.getSystemService(AudioManager::class.java)
            ?.playSoundEffect(AudioManager.FX_KEYPRESS_INVALID)
    }
}
