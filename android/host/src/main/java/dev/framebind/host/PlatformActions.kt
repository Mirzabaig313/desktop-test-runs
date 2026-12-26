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
 * The host actions core queues (`framebind-core/src/host_actions/mod.rs`): open a link, share
 * a text, play a haptic, open the app's settings page. Core decides what may go out; this side
 * treats each request as hostile input all the same, and a start that fails ends quietly with
 * the refusal feedback ([refuse]), with no log and no answer to the app.
 *
 * A link or a text arrives as a Java `String`, which cannot be wiped, so no field keeps one:
 * each is handed to the platform in the call that got it.
 *
 * No start needs a `<queries>` entry in the manifest: package visibility filters what an app
 * can query, not the activities it starts (not checked against the Android sources here).
 */
internal object PlatformActions {
    /**
     * The schemes a link may have, in lower case as core queues them: the twin of core's
     * `URL_SCHEMES`, compared with it by `PlatformActionsTest`.
     */
    val URL_SCHEMES = listOf("https", "http", "mailto", "tel")

    /** Whether [url] is there and its scheme is one of [URL_SCHEMES]. */
    fun opens(url: String?): Boolean {
        if (url == null) return false
        val colon = url.indexOf(':')
        return colon > 0 && url.substring(0, colon) in URL_SCHEMES
    }

    /** Whether [text] is there to share (core refuses an empty one before it is queued). */
    fun shares(text: String?): Boolean = !text.isNullOrEmpty()

    /**
     * Whether a request of [kind] runs now: a request that starts an activity runs only while
     * the activity is [started], since Android starts none for an app in the background; one
     * drained after `onStop` is dropped, as core drops the pending ones there. Every other kind
     * runs.
     */
    fun runs(kind: Int, started: Boolean): Boolean = started || kind !in STARTS

    private val STARTS = setOf(
        HostActivity.REQUEST_OPEN_URL,
        HostActivity.REQUEST_SHARE_TEXT,
        HostActivity.REQUEST_OPEN_APP_SETTINGS,
    )

    /**
     * The `HapticFeedbackConstants` value for a haptic [kind] (`HostActivity.HAPTIC_*`) on API
     * level [sdk], or null for a kind that is not one of them. A constant newer than [sdk]
     * falls back to the nearest older one (levels from the SDK's `api-versions.xml`).
     */
    // The API 34 constants are inlined at compile time, and each is used only at its level.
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

    /**
     * Runs [start]; a start no app takes (`ActivityNotFoundException`) or the system refuses
     * (`SecurityException`, as for a handler that needs a permission) runs [refused] instead.
     * Any other failure is a bug and propagates.
     */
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
     * Opens [url] with the app that handles it. Only components that accept
     * `CATEGORY_BROWSABLE`, which promise to be safe to open from a browser, receive it.
     */
    fun openUrl(activity: Activity, view: View, url: String?) {
        if (url == null || !opens(url)) return
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url))
            .addCategory(Intent.CATEGORY_BROWSABLE)
        startOrRefuse({ activity.startActivity(intent) }) { refuse(view) }
    }

    /** Shows the system share sheet with [text] as plain text. */
    fun shareText(activity: Activity, view: View, text: String?) {
        if (!shares(text)) return
        val send = Intent(Intent.ACTION_SEND)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT, text)
        val chooser = Intent.createChooser(send, null)
        startOrRefuse({ activity.startActivity(chooser) }) { refuse(view) }
    }

    /** Opens the app's own page of the system settings, where the user changes its permissions. */
    fun openAppSettings(activity: Activity, view: View) {
        val intent = Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", activity.packageName, null),
        )
        startOrRefuse({ activity.startActivity(intent) }) { refuse(view) }
    }

    /**
     * Plays haptic [kind] on [view]; an unknown kind plays nothing. It follows the system's
     * touch feedback setting.
     */
    fun haptic(view: View, kind: Long) {
        val constant = hapticConstant(kind, Build.VERSION.SDK_INT) ?: return
        view.performHapticFeedback(constant)
    }

    /**
     * The refusal feedback: a buzz and the "invalid key" click, which need no words translated,
     * each following its own system setting (touch feedback, touch sounds). Played for a paste
     * the field cannot take (see [Clipboard.Paste.Refused], and Rust's refusal over 512 Ki
     * units), a copy the clipboard refused (see [Clipboard.copy]) and a start no app took.
     */
    fun refuse(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.REJECT)
        view.context.getSystemService(AudioManager::class.java)
            ?.playSoundEffect(AudioManager.FX_KEYPRESS_INVALID)
    }
}
