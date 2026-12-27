package dev.framebind.host

import android.content.res.AssetManager
import android.os.Bundle
import android.view.Choreographer
import android.view.Surface
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo

/**
 * JNI entry points implemented in Rust (`framebind-android`), exported from the app's native
 * library ([HostActivity.nativeLibrary]), which [HostActivity] loads before its first call here.
 * Rust checks every value it gets here.
 */
object RustBridge {
    /**
     * Main thread, once, from [HostActivity.onCreate]. Returns a host handle, or 0 if the font
     * could not be loaded or the app failed to start (logged as `font_error=…` or
     * `render_error=AppInit`). [info] holds the host values by slot ([HostValues.info]: the
     * app's folders, its version name, the OS version, maker and model; null where unknown),
     * [versionCode] is `PackageInfo.longVersionCode`, [osLevel] `Build.VERSION.SDK_INT`, and
     * [accentLight] and [accentDark] the platform's accent pair as ARGB colours, [hasAccent]
     * false when it has none ([HostValues.accent]). Rust reads the locale itself, checks every
     * part, and leaves out one it refuses with one fixed `host_values=Refused` line naming its
     * slot or part, never its value; the rest reach the app before its first screen is built.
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
     * Main thread, once, from [HostActivity.onCreate] right after a non-zero [nativeCreate]: hands
     * the app's [assets] to Rust, which reads the APK's `assets/` folder through its native
     * manager (`framebind-android/src/assets/`, `jni_exports/assets.rs`) and keeps a global
     * reference to it until [nativeDestroy]. A dead [handle], a null or wrong object and a second
     * call install nothing; Rust logs one fixed `asset_error=` line.
     */
    @JvmStatic external fun nativeSetAssets(handle: Long, assets: AssetManager)

    /**
     * The display density (`DisplayMetrics.density`), the user's text size
     * (`Configuration.fontScale`), bold text (`Configuration.fontWeightAdjustment`: 0 when it is
     * unset, and before Android 12) and whether the system is in night mode. True when a frame
     * is wanted.
     */
    @JvmStatic external fun nativeConfig(
        host: Long,
        density: Float,
        fontScale: Float,
        fontWeightAdjustment: Int,
        dark: Boolean,
    ): Boolean

    /** System bar and cutout insets in px. True when a frame is wanted. */
    @JvmStatic external fun nativeInsets(
        host: Long,
        left: Int,
        top: Int,
        right: Int,
        bottom: Int,
    ): Boolean

    /**
     * Main thread. The height the soft keyboard covers at the window's bottom edge in px
     * (`WindowInsets.Type.ime()`'s bottom, 0 while none is shown), sent after [nativeInsets],
     * which still holds the keyboard in its bottom inset. Rust caps it and reads a negative value
     * as 0. True when a frame is wanted.
     */
    @JvmStatic external fun nativeKeyboardInset(host: Long, px: Int): Boolean

    /**
     * Draws into [surface] from now on. False when the renderer cannot start on it (no Vulkan
     * 1.1, or no native window).
     */
    @JvmStatic external fun nativeSurfaceCreated(
        host: Long,
        surface: Surface,
        width: Int,
        height: Int,
    ): Boolean

    /**
     * The surface's new size. [surface] is passed too: a window surface the system replaced
     * while valid comes as a change only, with the same `Surface` object over another native
     * window, which Rust then draws into as [nativeSurfaceCreated] would. False when that
     * fails, as for [nativeSurfaceCreated].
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
     * Main thread. True when another frame is wanted. [frameTimeNanos] is the frame's vsync time:
     * when Rust's vsync callback ([nativePostVsync]) or [nativeVsyncTimes] kept a present time
     * for exactly that frame time, the frame's present asks for it; a frame at any other time
     * asks for none.
     */
    @JvmStatic external fun nativeFrame(host: Long, frameTimeNanos: Long): Boolean

    /**
     * Main thread. Starts this host's vsync callback, which runs `Choreographer`'s frame callback
     * from Rust on Android 13 and later (API 33): the callback reads the frame's timelines, keeps
     * the present time its frame asks for, and calls [activity]'s `doFrame`, the same
     * frame work Java's callback runs. [activity] must implement `Choreographer.FrameCallback`.
     * True when the callback is ready and [nativePostVsync] may be used. False below API 33
     * (the caller does not ask there), when a function the callback needs is missing, and for a
     * bad host or activity: the frames then stay on Java's `postFrameCallback`. Calling it again
     * for a started host returns true.
     */
    @JvmStatic external fun nativeVsyncStart(
        host: Long,
        activity: Choreographer.FrameCallback,
    ): Boolean

    /**
     * Main thread. Posts one vsync callback for the next frame, in place of
     * `Choreographer.postFrameCallback`; its arrival calls the activity's `doFrame` unless it was
     * cancelled ([nativeCancelVsync]) or the host was destroyed. True when a callback is posted
     * or already waiting; false when [nativeVsyncStart] did not succeed or the callback cannot
     * be posted, and the caller posts through Java.
     */
    @JvmStatic external fun nativePostVsync(host: Long): Boolean

    /**
     * Main thread. The vsync callback posted by [nativePostVsync] no longer counts, as
     * `Choreographer.removeFrameCallback` would make it: a posted vsync callback cannot be
     * removed, so it still arrives, and does nothing. Nothing happens when none is posted.
     */
    @JvmStatic external fun nativeCancelVsync(host: Long)

    /**
     * Main thread. Keeps the present time of the frame at [frameTimeNanos], for the
     * [nativeFrame] that follows, as Rust's own vsync callback does for its frames: for a frame
     * of Java's choreographer ([TimedVsync]). [presentNanos] is when the frame is expected on
     * the screen and [nextPresentNanos] when the refresh after it is, 0 when that is not known:
     * the frame then asks for no time. All three are on the frame clock.
     */
    @JvmStatic external fun nativeVsyncTimes(
        host: Long,
        frameTimeNanos: Long,
        presentNanos: Long,
        nextPresentNanos: Long,
    )

    /**
     * The platform's fling limits and whether this host runs flings with the platform's
     * scroller ([enabled]; false leaves them to Rust's own curve). [minPx] and [maxPx] are
     * `ViewConfiguration`'s scaled minimum and maximum fling velocity, in px/s. Called in
     * `applyConfig` with every configuration, after [nativeConfig]. True when they changed, so
     * a frame is wanted.
     */
    @JvmStatic external fun nativeFlingConfig(
        host: Long,
        enabled: Boolean,
        minPx: Int,
        maxPx: Int,
    ): Boolean

    /**
     * One frame's reports on the flings the platform's scroller runs ([PlatformFlings]), for
     * the frame at [frameTimeNanos] (`doFrame`'s frame time, the one then passed to
     * [nativeFrame]). Called in `doFrame` before [nativeFrame], and only while a fling runs.
     * [data] holds [count] entries of four floats each, from index 0:
     * `[id, travelled px, speed px/s, state]`: the id from the start request, the distance
     * travelled from the start along the flung axis (never negative, never less than the last
     * report), the current speed (never negative), and the state (0 moving, 1 finished,
     * 2 dropped). At most 8 entries ([PlatformFlings.MAX_SAMPLE_FLOATS] floats); Rust reads no
     * more than [data] holds and ignores an entry with a bad value.
     */
    @JvmStatic external fun nativeFlingSamples(
        host: Long,
        frameTimeNanos: Long,
        data: FloatArray,
        count: Int,
    )

    /** The number of the last frame handed to the renderer, counting from 1; 0 before any. */
    @JvmStatic external fun nativeSubmittedFrames(host: Long): Long

    /**
     * The number of the newest frame presented: a frame numbered at most this is on screen or
     * replaced by one that is. `Long.MAX_VALUE` when no frame will come (no renderer, or it
     * stopped). Never blocks.
     */
    @JvmStatic external fun nativePresentedFrames(host: Long): Long

    /**
     * Whether the page under the system bars is dark, from the last frame's background (the
     * app's own theme included); the system's setting before the first frame.
     */
    @JvmStatic external fun nativePageDark(host: Long): Boolean

    /**
     * When the UI next needs a frame, in ns on the frame clock (`System.nanoTime`, the
     * `Choreographer` and `MotionEvent` clock): for a timer (a long press, a delayed press
     * highlight), for accessibility, or now while plugin work waits for the UI thread (a reply
     * or an event a call into the app left queued, which the frame delivers). -1 for none, and
     * always -1 while nothing is drawn (no surface). A time in the past means "now". Ask after
     * any call that wanted no frame.
     */
    @JvmStatic external fun nativeNextDeadlineNanos(host: Long): Long

    /**
     * One pointer of a touch event: `action` is `MotionEvent.getActionMasked`, `pointerId` that
     * pointer's `getPointerId`, `toolType` its `getToolType`, and `eventTimeNanos` the event's
     * `getEventTimeNanos()` (API 34 and later) or `getEventTime()` × 1 000 000. A move also sends
     * its historical samples, oldest first, each with its own time. `flags` is the event's
     * `getFlags()`, passed as it is: Rust reads `FLAG_WINDOW_IS_OBSCURED` and
     * `FLAG_WINDOW_IS_PARTIALLY_OBSCURED` and ignores every other bit, and drops a touch the
     * obscured flag marks unless the app accepts them. True when a frame is wanted. Runs on the
     * main thread.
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
     * One back event: `kind` is one of [HostActivity]'s `BACK_*` constants, `fraction` the
     * gesture's `BackEvent.getProgress()` (read for a progress only) and `edge` its
     * `getSwipeEdge()` (0 left, 1 right, 2 none; read for a start only, and any other value
     * counts as none). True when the app handled it (a screen pops or follows the gesture);
     * false leaves it to the platform.
     */
    @JvmStatic external fun nativeBack(host: Long, kind: Int, fraction: Float, edge: Int): Boolean

    /**
     * Whether the app would handle a back now (it has a screen to pop). Read after every call
     * into the host: the back callback is registered only while it is true, so a back on the
     * root screen goes to the platform (and Android plays its back-to-home animation).
     */
    @JvmStatic external fun nativeCanGoBack(host: Long): Boolean

    /**
     * One keyboard call on the focused field: `op` is one of [RustInputConnection]'s `OP_*`
     * codes, `text` a commit's or compose's text, `a` and `b` its numbers. Rust rejects the
     * whole call on a bad value: an unknown op, a negative count, a lone surrogate, or a
     * string over 1 MiB of UTF-16 (512 Ki units), which is rejected whole, never cut. True when
     * a frame is wanted (a field took the call).
     */
    @JvmStatic external fun nativeImeEdit(
        host: Long,
        op: Int,
        text: String?,
        a: Int,
        b: Int,
    ): Boolean

    /**
     * A keyboard query (`which` is one of [RustInputConnection]'s `TEXT_*`): up to `n` UTF-16
     * units before or after the selection (capped at 32 Ki units, 64 KiB), or the selected
     * text. Null without a focused field, and for the selected text when nothing is selected.
     * A secret answers one `•` per UTF-16 unit, never its text.
     */
    @JvmStatic external fun nativeImeText(host: Long, which: Int, n: Int): String?

    /**
     * Writes `[inputType, imeOptions, selStart, selEnd]` for the focused field's `EditorInfo`
     * to `out` (length 4). False without a focused field.
     */
    @JvmStatic external fun nativeEditorInfo(host: Long, out: IntArray): Boolean

    /**
     * A key press: `KeyEvent.getKeyCode`, `getMetaState` and `getUnicodeChar(metaState)`;
     * `repeat` when `getRepeatCount() > 0` (a held Enter or Space clicks once), and `soft` for a
     * soft keyboard's key (`FLAG_SOFT_KEYBOARD`, or one from [RustInputConnection]: its Up and
     * Down stay in the field). Send every hardware key, with or without a focused field. Menu
     * and Shift+F10 are the context-menu key. True when the UI handled it (an edit, a focus
     * move, a click); false leaves it to the platform (Back, Escape, any key while nothing is
     * focusable, and a D-pad's centre in a field, which shows the keyboard instead).
     *
     * A dead key goes as it came, with `COMBINING_ACCENT` in `unicodeChar`: Rust holds its
     * accent (shown as composing text) and composes it with the next key.
     *
     * Answers [KEY_HANDLED] when the UI took the key (otherwise it goes on to the platform)
     * and [KEY_FRAME] when a frame is wanted. The two differ after a held accent: Escape puts
     * the accent in (a frame) and still goes on to the platform.
     */
    @JvmStatic external fun nativeKey(
        host: Long,
        keyCode: Int,
        metaState: Int,
        unicodeChar: Int,
        repeat: Boolean,
        soft: Boolean,
    ): Int

    /** [nativeKey]'s answer bits; `framebind-android`'s `ime::KEY_*` match them. */
    const val KEY_HANDLED = 1
    const val KEY_FRAME = 2

    /**
     * The clipboard's text, after a paste request. True when the focused field took it (as
     * much as fits its limit); false when it was refused whole, being longer than 512 Ki UTF-16
     * units or not valid UTF-16 (the caller buzzes), or when no field has the focus.
     */
    @JvmStatic external fun nativePaste(host: Long, text: String): Boolean

    /**
     * Main thread. Writes the hinted fields that can be filled now to [out],
     * [HostAutofill.FIELD_INTS] numbers each ([HostAutofill]'s `FIELD_*` slots: an id, a hint, an
     * input type, a box in px and the focus; never a text or a length), as many as [out] holds and
     * at most [HostAutofill.MAX_FIELDS]. How many it wrote; 0 for a dead [host].
     */
    @JvmStatic external fun nativeAutofillFields(host: Long, out: IntArray): Int

    /**
     * Main thread. The text the user's autofill service gives for the field [id]. True when the
     * field took it, so a frame is wanted. Rust refuses it whole, with nothing changed and nothing
     * logged, for an id no field on the screen has, a field that cannot be filled now, an app in
     * the background, and a text that is empty, over 512 Ki UTF-16 units or not valid UTF-16. It
     * wipes its own copies; [text] itself cannot be wiped.
     */
    @JvmStatic external fun nativeAutofill(host: Long, id: Int, text: String): Boolean

    /**
     * The clipboard took the copy request with `serial`; a cut's text is deleted only now, so
     * a copy the system refused loses nothing. True when a field changed.
     */
    @JvmStatic external fun nativeCopied(host: Long, serial: Long): Boolean

    /**
     * Main thread. The next platform request: `[kind, a, b, c, d]` in `out` (length 5), its
     * text (a copy's, a link to open, a text to share) as the return. Kind -1 when there is
     * none. `kind` is one of [HostActivity]'s `REQUEST_*` constants. Drain after every call
     * into the host.
     */
    @JvmStatic external fun nativeTakeRequest(host: Long, out: LongArray): String?

    /**
     * Whether the Activity is started: true from `onStart`, false from `onStop`. Going to the
     * background masks a revealed password and hands accessibility the masked tree at once;
     * flush afterwards to raise its events. Then, unless the app keeps its text in the
     * background, the host wipes what was shown, sends the render thread a purge and draws no
     * frame until `true` comes. Main thread.
     */
    @JvmStatic external fun nativeForeground(host: Long, foreground: Boolean)

    /**
     * Main thread, from `onResume` (true) and `onPause` (false): whether the app takes input
     * while shown (`Env::lifecycle` reads `Inactive` while false and the app is started). True
     * when it changed, so a frame is wanted.
     */
    @JvmStatic external fun nativeActive(host: Long, active: Boolean): Boolean

    /**
     * Main thread, from [HostActivity]'s configuration step: Rust reads the system locale again
     * (`Locale.getDefault().toLanguageTag()`) and passes a changed one to the app
     * (`Env::locale`); a tag it refuses changes nothing. True when it changed, so a frame is
     * wanted.
     */
    @JvmStatic external fun nativeLocale(host: Long): Boolean

    /**
     * Main thread, from [HostActivity]'s configuration step: the platform's accent pair as ARGB
     * colours ([HostValues.accent]), [has] false when it has none. A colour that is not opaque
     * is refused and the app gets none (`Env::system_accent`). True when it changed, so a frame
     * is wanted.
     */
    @JvmStatic external fun nativeSystemAccent(
        host: Long,
        light: Int,
        dark: Int,
        has: Boolean,
    ): Boolean

    /**
     * Whether the UI should use less ([PowerSaving]): the battery saver is on or the device is
     * of a low-memory class. Sent before the first frame and on every change. True when the
     * value changed: pass it to `scheduleFrame`, so what reads it is redrawn.
     */
    @JvmStatic external fun nativePowerSaving(host: Long, saving: Boolean): Boolean

    /**
     * Whether the user turned animations off ([ReduceMotion]): the platform's animator duration
     * scale is 0. Sent before the first frame and on every change, on the main thread. True when
     * the value changed: pass it to `scheduleFrame`, so what reads it is redrawn.
     */
    @JvmStatic external fun nativeReduceMotion(host: Long, reduce: Boolean): Boolean

    /**
     * `onTrimMemory(level)`: under memory pressure Rust drops its caches of laid-out text (the
     * next frame lays the text out again). `TRIM_MEMORY_UI_HIDDEN` alone keeps them. True when
     * a frame is wanted.
     */
    @JvmStatic external fun nativeTrimMemory(host: Long, level: Int): Boolean

    /**
     * `AccessibilityNodeProvider.createAccessibilityNodeInfo` for [view] (the UI's view):
     * `virtualId` is `HOST_VIEW_ID` (-1) or a node's id. Null for any other value or a node
     * that is gone.
     */
    @JvmStatic external fun nativeA11yNodeInfo(
        host: Long,
        view: View,
        virtualId: Int,
    ): AccessibilityNodeInfo?

    /**
     * `AccessibilityNodeProvider.findFocus`: `focusType` is `FOCUS_INPUT` or
     * `FOCUS_ACCESSIBILITY`. Null for none or another value.
     */
    @JvmStatic external fun nativeA11yFindFocus(
        host: Long,
        view: View,
        focusType: Int,
    ): AccessibilityNodeInfo?

    /**
     * `AccessibilityNodeProvider.performAction`. True when it was carried out; false for a bad
     * id, an action the node does not offer, or one the UI refused (a node that just went, a
     * scroll at its end).
     */
    @JvmStatic external fun nativeA11yAction(
        host: Long,
        virtualId: Int,
        action: Int,
        arguments: Bundle?,
    ): Boolean

    /**
     * A hover event (touch exploration): `action` is `getActionMasked`, `x` and `y` in view px.
     * True when accessibility took it. Only `ACTION_HOVER_ENTER`, `_MOVE` and `_EXIT` at a
     * finite point are taken.
     */
    @JvmStatic external fun nativeA11yHover(host: Long, action: Int, x: Float, y: Float): Boolean

    /**
     * Raises the events queued by any call above or by a frame. Call after each of them,
     * outside any Rust borrow.
     */
    @JvmStatic external fun nativeA11yFlush(host: Long, view: View)

    /**
     * Accessibility was turned off: Rust drops its adapter, with its copy of what is on screen,
     * and builds no tree until a service asks for a node again.
     */
    @JvmStatic external fun nativeA11yDeactivate(host: Long)

    @JvmStatic external fun nativeDestroy(host: Long)

    // The plugin channel. A plugin handle (`bridge`) is one reference to the host's plugin
    // queue, separate from the host: the pump thread and plugin threads use it, never `host`.
    // It stays valid after nativeDestroy (the queue is closed then) until nativePluginRelease.
    // It is a number in a table on the Rust side, not an address: a zero, unknown or released
    // handle is refused by every plugin function.
    //
    // The rule the Kotlin plugin bridge keeps: plugins never touch RustBridge. The bridge
    // gates every nativePluginReply and nativePluginEvent behind a lock or an in-flight
    // counter, and calls nativePluginRelease only after the pump thread has joined and the
    // gate is shut (no call in flight, none can start).

    /**
     * Main thread. A handle for the plugin functions below, or 0 for a bad host or a full table
     * (8 handles, `MAX_PLUGIN_BRIDGES` in Rust's `plugin_handles/mod.rs`). Release each handle with
     * [nativePluginRelease].
     */
    @JvmStatic external fun nativePluginBridge(host: Long): Long

    /**
     * Pump thread (one thread only). Blocks until Rust sends a message, in the plugin message
     * codec, and returns it: a call, a cancel, a listen, an unlisten, or the one-byte wake,
     * kind 4, which needs no handling: the delivery posted after it runs the values. Once the
     * queue is closed ([nativePluginClose]) it blocks no more: it returns each call that still
     * waited, then null, and null from then on; null at once once the host is destroyed. A
     * sensitive call's bytes are in the returned array only: zero-fill it after handing it on.
     *
     * Every time this returns, the pump posts one [nativePluginDeliver] to the main thread:
     * when Rust could not hand a message over (Java out of memory) it answered the call
     * "host gone" itself, and that answer waits for the main thread.
     */
    @JvmStatic external fun nativePluginWait(bridge: Long): ByteArray?

    /**
     * Any thread. The reply to call `id`: `status` is a `REPLY_*` code of `framebind-android`'s
     * `plugin_native` (0 ok, 1 unknown method, 2 bad message, 3 plugin error, 4 missing,
     * 5 host gone, 6 too large, 7 busy: a queue in front of the plugin was full; any other is
     * a bad message); `code` and `message` (cut to
     * 256 chars) are read for a plugin error, `payload` for ok only. Rust copies the payload:
     * zero-fill the array afterwards. A payload over 64 MiB fails the call, and one over the
     * channel's limit fails it too large (the plugin bridge sends status 6 instead of a reply
     * over the plugin's `maxMessage`). True when the main thread must call
     * [nativePluginDeliver].
     *
     * Only the plugin bridge calls this (plugins never touch [RustBridge]), through its gate:
     * never once the gate is shut for [nativePluginRelease].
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
     * Any thread. Event `event` on `channel`. Rust copies the payload: zero-fill the array
     * afterwards. Dropped (false) while nobody listens, over the channel's limit, or over
     * 64 MiB (the plugin bridge drops one over the plugin's `maxMessage` before this). True
     * when the main thread must call [nativePluginDeliver].
     *
     * Only the plugin bridge calls this (plugins never touch [RustBridge]), through its gate:
     * never once the gate is shut for [nativePluginRelease].
     */
    @JvmStatic external fun nativePluginEvent(
        bridge: Long,
        channel: String,
        event: Int,
        payload: ByteArray,
    ): Boolean

    /**
     * Main thread. Runs the reply callbacks and event listeners waiting for the UI thread, and
     * the values sent to the UI thread through `ui_channel`. True when a frame is wanted. Post
     * it when [nativePluginReply] or [nativePluginEvent] returns true, once every time
     * [nativePluginWait] returns, and, while there is no surface (no frame delivers plugin
     * work then), once after a call into the app.
     */
    @JvmStatic external fun nativePluginDeliver(host: Long): Boolean

    /**
     * Main thread. Closes the queue and waits for nothing: the pump takes each call that still
     * waits ([nativePluginWait]) and then gets null, pending calls fail with "host gone", and
     * later replies and events are dropped. What no pump takes, [nativeDestroy] drops. The plugin
     * bridge calls it (plugins never touch [RustBridge]) before shutting its gate.
     */
    @JvmStatic external fun nativePluginClose(bridge: Long)

    /**
     * Frees the handle, once the pump thread has ended and no other call with it is running or
     * can start: the plugin bridge calls it only after [nativePluginClose], after the pump
     * thread has joined, and with its reply/event gate shut (no call in flight, none can
     * start). Zero the handle. A second release, or a released handle passed to any plugin
     * function, finds nothing on the Rust side and does nothing.
     */
    @JvmStatic external fun nativePluginRelease(bridge: Long)
}
