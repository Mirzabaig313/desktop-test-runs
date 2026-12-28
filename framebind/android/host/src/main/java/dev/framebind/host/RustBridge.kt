package dev.framebind.host

import android.content.res.AssetManager
import android.os.Bundle
import android.view.Choreographer
import android.view.Surface
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo

/**
 * The JNI entry points of `framebind-android`, which are part of the app's native library
 * ([HostActivity.nativeLibrary]). For [HostActivity] and the plugin bridge only.
 *
 * `host` is [nativeCreate]'s handle and stays on the main thread. A function that returns "true
 * when a frame is wanted" leaves asking for the frame to its caller. Rust checks every value it
 * gets.
 */
object RustBridge {
    /**
     * Returns a host handle, or 0 when the font could not be loaded or the app failed to start.
     * Rust logs which as `font_error=` or `render_error=`.
     *
     * [info] holds [HostValues.info]'s slots, null where unknown. [versionCode] is
     * `PackageInfo.longVersionCode` and [osLevel] is `Build.VERSION.SDK_INT`. [accentLight] and
     * [accentDark] are ARGB and count only when [hasAccent] is true. A value that Rust refuses is
     * left out, and logged by its slot.
     */
    @JvmStatic external fun nativeCreate(
        fontPath: String,
        info: Array<String?>,
        versionCode: Long,
        osLevel: Int,
        accentLight: Int,
        accentDark: Int,
        hasAccent: Boolean,
    ): Long

    /**
     * Main thread, once, right after [nativeCreate]. Rust reads the APK's `assets/` folder through
     * [assets] until [nativeDestroy]. A second call does nothing.
     */
    @JvmStatic external fun nativeSetAssets(handle: Long, assets: AssetManager)

    /**
     * [density] is `DisplayMetrics.density`. [fontWeightAdjustment] is 0 when unset and before
     * Android 12. True when a frame is wanted.
     */
    @JvmStatic external fun nativeConfig(
        host: Long,
        density: Float,
        fontScale: Float,
        fontWeightAdjustment: Int,
        dark: Boolean,
    ): Boolean

    /**
     * System bar and cutout insets in px. [bottom] includes the keyboard. True when a frame is
     * wanted.
     */
    @JvmStatic external fun nativeInsets(
        host: Long,
        left: Int,
        top: Int,
        right: Int,
        bottom: Int,
    ): Boolean

    /**
     * The height in px that the soft keyboard covers, 0 while none is shown. Sent after
     * [nativeInsets]. True when a frame is wanted.
     */
    @JvmStatic external fun nativeKeyboardInset(host: Long, px: Int): Boolean

    /**
     * Draws into [surface] from now on. False when the renderer cannot start on it: no Vulkan 1.1,
     * or no native window.
     */
    @JvmStatic external fun nativeSurfaceCreated(
        host: Long,
        surface: Surface,
        width: Int,
        height: Int,
    ): Boolean

    /**
     * The surface's new size. Android can replace a window's surface and report only a change, with
     * the same `Surface` object. Rust then draws into the new one. False as for
     * [nativeSurfaceCreated].
     */
    @JvmStatic external fun nativeSurfaceChanged(
        host: Long,
        surface: Surface,
        width: Int,
        height: Int,
    ): Boolean

    /** Returns only after the renderer has stopped using the surface. */
    @JvmStatic external fun nativeSurfaceDestroyed(host: Long)

    /**
     * Builds and submits a frame. True when another one is wanted. [frameTimeNanos] is the frame's
     * vsync time. The frame asks for a present time only when [nativePostVsync]'s callback or
     * [nativeVsyncTimes] kept one for exactly this vsync.
     */
    @JvmStatic external fun nativeFrame(host: Long, frameTimeNanos: Long): Boolean

    /**
     * Prepares Rust's vsync callback, which calls [activity]'s `doFrame`. True when
     * [nativePostVsync] can be used. False below API 33, and when the system lacks a function it
     * needs.
     */
    @JvmStatic external fun nativeVsyncStart(
        host: Long,
        activity: Choreographer.FrameCallback,
    ): Boolean

    /**
     * Posts one callback for the next vsync. True when one is posted or already waiting. False when
     * the caller has to post through Java.
     */
    @JvmStatic external fun nativePostVsync(host: Long): Boolean

    /** Makes the posted vsync callback do nothing. It cannot be removed, so it still arrives. */
    @JvmStatic external fun nativeCancelVsync(host: Long)

    /**
     * Keeps the present time for the [nativeFrame] at [frameTimeNanos], for a frame that Java's
     * choreographer started. [nextPresentNanos] is the refresh after it, or 0 when unknown: the
     * frame then asks for no time.
     */
    @JvmStatic external fun nativeVsyncTimes(
        host: Long,
        frameTimeNanos: Long,
        presentNanos: Long,
        nextPresentNanos: Long,
    )

    /**
     * `ViewConfiguration`'s scaled fling limits in px/s. With [enabled] false Rust uses its own
     * curve and not the platform's scroller. True when a frame is wanted.
     */
    @JvmStatic external fun nativeFlingConfig(
        host: Long,
        enabled: Boolean,
        minPx: Int,
        maxPx: Int,
    ): Boolean

    /**
     * Reports on the running flings, before the [nativeFrame] for the same [frameTimeNanos].
     *
     * [data] holds [count] entries of four floats: the id, the distance from the start in px, the
     * speed in px/s and the state (0 moving, 1 finished, 2 dropped). Neither the distance nor the
     * speed is negative, and the distance never shrinks. Rust ignores an entry with a bad value.
     */
    @JvmStatic external fun nativeFlingSamples(
        host: Long,
        frameTimeNanos: Long,
        data: FloatArray,
        count: Int,
    )

    /** The number of the last frame handed to the renderer, counted from 1. 0 before the first. */
    @JvmStatic external fun nativeSubmittedFrames(host: Long): Long

    /**
     * The number of the newest frame presented. `Long.MAX_VALUE` when the renderer has stopped and
     * no frame will come. Never blocks.
     */
    @JvmStatic external fun nativePresentedFrames(host: Long): Long

    /**
     * Whether the page under the system bars is dark, as the last frame drew it. Before the first
     * frame this is the system's setting.
     */
    @JvmStatic external fun nativePageDark(host: Long): Boolean

    /**
     * When the UI next needs a frame, in ns on the `System.nanoTime` clock: for a timer, for
     * accessibility or for plugin work that waits. A time in the past means now, and -1 means
     * never. Always -1 without a surface.
     */
    @JvmStatic external fun nativeNextDeadlineNanos(host: Long): Long

    /**
     * One pointer of a touch event. [action] is `getActionMasked` and [flags] is `getFlags`. Rust
     * drops touches through an overlay (`FLAG_WINDOW_IS_OBSCURED`) unless the app accepts them.
     * True when a frame is wanted.
     */
    @JvmStatic external fun nativeTouch(
        host: Long,
        action: Int,
        pointerId: Int,
        toolType: Int,
        x: Float,
        y: Float,
        eventTimeNanos: Long,
        flags: Int,
    ): Boolean

    /**
     * One back event. [kind] is one of [HostActivity]'s `BACK_*`. [fraction] is read for a progress
     * only and [edge] (0 left, 1 right, 2 none) for a start only. False when the app did not take
     * it and the platform should.
     */
    @JvmStatic external fun nativeBack(host: Long, kind: Int, fraction: Float, edge: Int): Boolean

    /** Whether the app has a screen to pop. */
    @JvmStatic external fun nativeCanGoBack(host: Long): Boolean

    /**
     * One call from the keyboard. [op] is one of [RustInputConnection]'s `OP_*`. A call with a bad
     * value has no effect at all: an unknown op, a negative count, a lone surrogate or more than
     * 512 Ki UTF-16 units. True when a frame is wanted.
     */
    @JvmStatic external fun nativeImeEdit(
        host: Long,
        op: Int,
        text: String?,
        a: Int,
        b: Int,
    ): Boolean

    /**
     * The text around the selection. [which] is one of [RustInputConnection]'s `TEXT_*` and [n] the
     * most UTF-16 units to return, at most 32 Ki. A secret field answers with one `•` for each
     * unit. Null without a focused field, or when nothing is selected.
     */
    @JvmStatic external fun nativeImeText(host: Long, which: Int, n: Int): String?

    /**
     * Writes the focused field's `[inputType, imeOptions, selStart, selEnd]` to [out], which has a
     * length of 4. False without a focused field.
     */
    @JvmStatic external fun nativeEditorInfo(host: Long, out: IntArray): Boolean

    /**
     * A key press, with `KeyEvent`'s values. [repeat] marks a held key and [soft] one from the soft
     * keyboard. Answers [KEY_HANDLED] and [KEY_FRAME].
     *
     * A dead key goes as it came, with `COMBINING_ACCENT` in [unicodeChar]. Rust composes it with
     * the next key. After a held accent the two bits can differ: Escape puts the accent in, which
     * needs a frame, and still goes on to the platform.
     */
    @JvmStatic external fun nativeKey(
        host: Long,
        keyCode: Int,
        metaState: Int,
        unicodeChar: Int,
        repeat: Boolean,
        soft: Boolean,
    ): Int

    /** The bits of [nativeKey]'s answer: the UI took the key, and a frame is wanted. */
    const val KEY_HANDLED = 1
    const val KEY_FRAME = 2

    /**
     * Answers a paste request. The field takes as much as fits its limit. False without a focused
     * field, and for a text that is longer than 512 Ki UTF-16 units or not valid.
     */
    @JvmStatic external fun nativePaste(host: Long, text: String): Boolean

    /**
     * Writes the hinted fields that can be filled now to [out], each as [HostAutofill.FIELD_INTS]
     * numbers, and returns how many. Never a text or its length.
     */
    @JvmStatic external fun nativeAutofillFields(host: Long, out: IntArray): Int

    /**
     * Fills the field [id] with a text from the user's autofill service. False when Rust refused
     * it: the field is gone or cannot be filled, the app is in the background, or the text is
     * empty, not valid or longer than 512 Ki UTF-16 units. Rust wipes its copies, but [text] itself
     * cannot be wiped.
     */
    @JvmStatic external fun nativeAutofill(host: Long, id: Int, text: String): Boolean

    /**
     * The clipboard took the copy with this [serial]. Only now does a cut delete its text. True
     * when a field changed.
     */
    @JvmStatic external fun nativeCopied(host: Long, serial: Long): Boolean

    /**
     * Takes the next request to the platform. Writes the kind, one of [HostActivity]'s `REQUEST_*`,
     * and four numbers to [out], and returns its text, if any. Ask after every call into the host
     * until the kind is -1.
     */
    @JvmStatic external fun nativeTakeRequest(host: Long, out: LongArray): String?

    /**
     * True from `onStart`, false from `onStop`. In the background Rust masks a revealed password,
     * wipes what was shown unless the app keeps its text, and draws no frame. Call
     * [nativeA11yFlush] afterwards.
     */
    @JvmStatic external fun nativeForeground(host: Long, foreground: Boolean)

    /** True from `onResume`, false from `onPause`. True when it changed and a frame is wanted. */
    @JvmStatic external fun nativeActive(host: Long, active: Boolean): Boolean

    /** Reads the system's locale again. True when it changed and a frame is wanted. */
    @JvmStatic external fun nativeLocale(host: Long): Boolean

    /**
     * The platform's accent colours as ARGB, [has] false without one. Rust refuses a colour that is
     * not opaque. True when it changed and a frame is wanted.
     */
    @JvmStatic external fun nativeSystemAccent(
        host: Long,
        light: Int,
        dark: Int,
        has: Boolean,
    ): Boolean

    /**
     * Whether the UI should use less power ([PowerSaving]). True when it changed and a frame is
     * wanted.
     */
    @JvmStatic external fun nativePowerSaving(host: Long, saving: Boolean): Boolean

    /**
     * Whether the user turned animations off ([ReduceMotion]). True when it changed and a frame is
     * wanted.
     */
    @JvmStatic external fun nativeReduceMotion(host: Long, reduce: Boolean): Boolean

    /**
     * `onTrimMemory`'s [level]. Under memory pressure Rust drops its laid-out text.
     * `TRIM_MEMORY_UI_HIDDEN` alone keeps it. True when a frame is wanted.
     */
    @JvmStatic external fun nativeTrimMemory(host: Long, level: Int): Boolean

    /** [virtualId] is `HOST_VIEW_ID` or a node's id. Null for a node that is gone. */
    @JvmStatic external fun nativeA11yNodeInfo(
        host: Long,
        view: View,
        virtualId: Int,
    ): AccessibilityNodeInfo?

    /** [focusType] is `FOCUS_INPUT` or `FOCUS_ACCESSIBILITY`. */
    @JvmStatic external fun nativeA11yFindFocus(
        host: Long,
        view: View,
        focusType: Int,
    ): AccessibilityNodeInfo?

    /**
     * False when the node is gone, does not offer the action, or the UI refused it, such as a
     * scroll at its end.
     */
    @JvmStatic external fun nativeA11yAction(
        host: Long,
        virtualId: Int,
        action: Int,
        arguments: Bundle?,
    ): Boolean

    /** A hover event of touch exploration, in view px. True when accessibility took it. */
    @JvmStatic external fun nativeA11yHover(host: Long, action: Int, x: Float, y: Float): Boolean

    /** Raises the accessibility events that the calls above and the frames queued. */
    @JvmStatic external fun nativeA11yFlush(host: Long, view: View)

    /**
     * Accessibility was turned off. Rust drops its copy of what is on screen until a service asks
     * for a node again.
     */
    @JvmStatic external fun nativeA11yDeactivate(host: Long)

    @JvmStatic external fun nativeDestroy(host: Long)

    // The plugin channel. A `bridge` handle is a reference to the host's plugin queue that other
    // threads may use. It stays valid after nativeDestroy, until nativePluginRelease. Rust refuses
    // a zero, unknown or released handle.
    //
    // Only the plugin bridge calls these, never a plugin. It releases the handle once the pump
    // thread has ended and no reply or event is under way.

    /**
     * Main thread. 0 for a bad host, or when 8 handles are in use already. Release it with
     * [nativePluginRelease].
     */
    @JvmStatic external fun nativePluginBridge(host: Long): Long

    /**
     * Pump thread. Blocks until Rust sends a message, and returns it encoded: a call, a cancel, a
     * listen, an unlisten or a wake (kind 4), which carries nothing. After [nativePluginClose] it
     * returns the calls that still wait and then null.
     *
     * Overwrite a sensitive call's array after use, since it is the only copy. Post one
     * [nativePluginDeliver] each time this returns, also after a wake: Rust may have answered a
     * call itself, and that answer waits for the main thread.
     */
    @JvmStatic external fun nativePluginWait(bridge: Long): ByteArray?

    /**
     * Any thread. Replies to the call [id]. [status] is one of `PluginBridge`'s `REPLY_*`. [code]
     * and [message] (cut to 256 characters) are read for a plugin error, [payload] for ok. True
     * when the main thread must call [nativePluginDeliver].
     *
     * Rust copies the payload, so overwrite the array afterwards. One over 64 MiB, or over the
     * channel's limit, fails the call.
     */
    @JvmStatic external fun nativePluginReply(
        bridge: Long,
        id: Long,
        status: Int,
        code: Int,
        message: String?,
        payload: ByteArray?,
    ): Boolean

    /**
     * Any thread. Sends an event. Dropped, with false, while nobody listens or when it is over the
     * channel's limit or 64 MiB. True when the main thread must call [nativePluginDeliver]. Rust
     * copies the payload, so overwrite the array afterwards.
     */
    @JvmStatic external fun nativePluginEvent(
        bridge: Long,
        channel: String,
        event: Int,
        payload: ByteArray,
    ): Boolean

    /**
     * Main thread. Runs the replies, the events and the `ui_channel` values that wait for the UI.
     * True when a frame is wanted. Frames do the same, so this is needed only when one of the
     * functions above asks for it, and without a surface.
     */
    @JvmStatic external fun nativePluginDeliver(host: Long): Boolean

    /**
     * Main thread. Closes the queue without waiting for the pump. Pending calls fail with "host
     * gone", and later replies and events are dropped.
     */
    @JvmStatic external fun nativePluginClose(bridge: Long)

    /**
     * Frees the handle. Only after [nativePluginClose], when the pump thread has ended and no other
     * call with the handle runs or can start. A second release does nothing.
     */
    @JvmStatic external fun nativePluginRelease(bridge: Long)
}
