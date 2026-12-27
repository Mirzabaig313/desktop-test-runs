package dev.framebind.host

import android.Manifest
import android.annotation.TargetApi
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.database.ContentObserver
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Choreographer
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.ViewConfiguration
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.animation.AnimationUtils
import android.view.contentcapture.ContentCaptureManager
import android.view.inputmethod.InputMethodManager
import android.widget.TextView
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.io.File
import java.util.concurrent.Executor
import dev.framebind.host.plugin.JniRustPluginQueue
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginBridge
import dev.framebind.host.plugin.PluginPlatform
import dev.framebind.host.plugin.requestedPermissions

/**
 * The Activity that hosts a Rust app: it owns the surface, the frame loop, input, the keyboard,
 * the clipboard, back and accessibility, and passes each to the app's native library. An app
 * subclasses it and names its library ([nativeLibrary]); its manifest declares the subclass.
 *
 * The UI is drawn into the window's own surface (`Window.takeSurface`), not into a
 * `SurfaceView`: the window has one layer and one set of buffers, the renderer's. The view
 * hierarchy then draws nothing; its one view, [HostView], keeps the focus, the keyboard, the
 * accessibility nodes and the insets. The surface is taken only once the native host exists,
 * so a start that fails before that still shows its message.
 *
 * The app's manifest declares, on the subclass:
 * - `android:hardwareAccelerated="false"`. The host draws the window itself, so Android's
 *   renderer would draw nothing, yet for an accelerated activity the system still starts it
 *   (`HardwareRenderer.preload`) with its own GPU context: about 10 MB on the maintainer's
 *   phone. A start with it on fails in a debuggable build.
 * - `android:configChanges` with at least `orientation|screenSize|smallestScreenSize|
 *   screenLayout` (the gallery's list adds the theme, text size, density, keyboard and
 *   language changes). Without them a change of size alone recreates the activity in the old
 *   window, kept for it: the new activity gets the window's surface holder but never
 *   `surfaceCreated`, because the surface already exists. The host then starts drawing at the
 *   window's first `surfaceChanged` or redraw request; until one comes nothing is drawn (the
 *   window shows the old activity's last frame, or nothing), and a release build does not say
 *   why. A debuggable build refuses to start without them.
 * - `android:windowSoftInputMode="adjustResize"` (with `stateHidden`): the keyboard reaches the
 *   page as a bottom inset and the window never pans.
 * The host asks for a window without a title or an action bar itself, and lays the page out
 * edge to edge on every Android version, so [HostView] covers the window and the surface.
 */
abstract class HostActivity : Activity(), SurfaceHolder.Callback2, Choreographer.FrameCallback {
    /** The app's native library, without `lib` and `.so`. */
    protected abstract val nativeLibrary: String

    /**
     * True only in local test builds that must take screenshots: it skips `FLAG_SECURE`. Never
     * true in a store build.
     */
    protected open val allowScreenshots: Boolean
        get() = false

    /**
     * The app's plugins, the native halves of its plugin channels: listed once, read once in
     * `onCreate`. Two with one channel name, or an empty name, fail the start
     * (`IllegalStateException`).
     *
     * Request codes 0x7000 to 0xFFFF belong to the plugin bridge (`PluginHost.requestPermission`
     * and `startForResult`): a subclass must not use them, and one that overrides
     * `onActivityResult` or `onRequestPermissionsResult` must call `super`, which routes the
     * bridge's results. A result in that range that no request is waiting for (one meant for an
     * activity since recreated) is dropped.
     */
    protected open val plugins: List<Plugin>
        get() = emptyList()

    private var host = 0L
    private var hasSurface = false
    /**
     * The posted frame callback and the rules that post and remove it ([FrameScheduling]); Rust
     * runs the vsync callbacks of this host on API 33 and later, once `nativeVsyncStart`
     * succeeded (`rustVsync`).
     */
    private val frames = FrameScheduling(object : FramePoster {
        override fun postRust() = RustBridge.nativePostVsync(host)

        override fun cancelRust() = RustBridge.nativeCancelVsync(host)

        override fun postJava() {
            val timed = timedVsync
            if (timed != null) {
                timed.post()
            } else {
                Choreographer.getInstance().postFrameCallback(this@HostActivity)
            }
        }

        override fun postJavaDelayed(delayMs: Long) =
            Choreographer.getInstance().postFrameCallbackDelayed(this@HostActivity, delayMs)

        override fun removeJava() {
            timedVsync?.remove()
            Choreographer.getInstance().removeFrameCallback(this@HostActivity)
        }
    })
    /**
     * Java's vsync callback with the present times, for the frames while a finger is down
     * ([FrameScheduling.onTouch]). Null where Rust runs no vsync callback (`rustVsync`):
     * every frame is then Java's plain frame callback.
     */
    private var timedVsync: TimedVsync? = null
    /** The `OnBackInvokedCallback` (API 33+; typed `Any` so older phones never load the class). */
    private var backCallback: Any? = null
    private var backRegistered = false
    private var view: HostView? = null
    /** Whether the keyboard shows, from the window insets. */
    private var imeVisible = false
    /** [drainRequests] is running (a paste or a copy it answers calls back into it). */
    private var draining = false
    private val request = LongArray(REQUEST_ARRAY_LENGTH)
    /** The plugin channel's Kotlin half; null without a host, and once shut down. */
    private var pluginBridge: PluginBridge? = null
    /** [scheduleFrame] runs for a plugin delivery that ran nothing: it asks for no other. */
    private var quietDelivery = false
    /** Between `onStart` and `onStop`; the host draws no frame while stopped. */
    private var started = false
    /** Scratch for `nativeEditorInfo` when a key asks whether a field is focused. */
    private val editorInfo = IntArray(4)
    /**
     * The renderer could not start on the window's surface. Saved with the instance state: the
     * activity is recreated to show its message, since a window whose surface was taken never
     * draws a view (see [surfaceCreated]).
     */
    private var graphicsFailed = false
    /**
     * The window's "drawn" reports waiting for the frame they asked for (see
     * [surfaceRedrawNeededAsync]).
     */
    private val drawnReports = ArrayList<Runnable>()
    /** The frame [drawnReports] wait for, as `nativeSubmittedFrames` numbers it. */
    private var reportFrame = 0L
    /** `SystemClock.uptimeMillis` after which [drawnReports] run anyway; 0 while none wait. */
    private var reportDeadline = 0L

    /** The battery-saver receiver, registered from `onStart` to `onStop` ([PowerSaving]). */
    private var powerReceiver: BroadcastReceiver? = null
    /** The animation-setting observer, registered from `onStart` to `onStop` ([ReduceMotion]). */
    private var motionObserver: ContentObserver? = null
    /** [reportCheck] is posted. */
    private var reportPosted = false
    private val reportCheck = Choreographer.FrameCallback {
        reportPosted = false
        checkDrawnReports()
    }
    /** Whether the bar icons were last made for a dark page; null before the first time. */
    private var barsDark: Boolean? = null
    /**
     * The flings the platform's scroller runs for the UI; scrollers are made at the first
     * fling.
     */
    private val flings = PlatformFlings(
        { OverScrollerFlingScroller(this) },
        MsClock(AnimationUtils::currentAnimationTimeMillis),
    )
    /** Each frame's fling reports for `nativeFlingSamples`, made once. */
    private val flingOut = FloatArray(PlatformFlings.MAX_SAMPLE_FLOATS)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ManifestCheck.verify(this)
        // The UI covers the whole window, as the surface it draws to does; before the content.
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        // The JNI entry points live in the app's library: loaded before the first call into it.
        // Loading it again (a recreated Activity) does nothing. A library that is missing or
        // does not load (an undefined symbol) is a failed start, not a crash: see below.
        val loaded = try {
            System.loadLibrary(nativeLibrary)
            true
        } catch (e: UnsatisfiedLinkError) {
            false
        }
        // Keep the app's content out of screenshots and the recents thumbnail. Only local test
        // builds that set [allowScreenshots] skip this. Set here, before the window and its
        // surface exist (they are made after onResume), so no frame is ever drawn without it.
        if (!allowScreenshots) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE,
            )
        }
        // FLAG_SECURE already limits content capture to activity-level events; a build with
        // screenshots allowed has no FLAG_SECURE, so capture is turned off for the app here
        // too. The view excludes itself as well (HostView). Not kept across a reboot,
        // so every launch asks again.
        getSystemService(ContentCaptureManager::class.java)?.setContentCaptureEnabled(false)
        hideOverlayWindows()
        // The activity this one replaces failed to start the renderer (see surfaceCreated):
        // this one only shows why, in a window it leaves to the view hierarchy.
        if (savedInstanceState?.getBoolean(STATE_GRAPHICS_FAILED) == true) {
            graphicsFailed = true
            showMessage(R.string.vulkan_unsupported)
            return
        }
        // Without the library no native call is made, in any callback: `host` stays 0, which
        // every one of them checks first, and the view that would call in is never made.
        if (!loaded) {
            showMessage(R.string.app_failed)
            return
        }
        val fontPath = FONT_PATHS.firstOrNull { File(it).exists() }
        if (fontPath == null) {
            showMessage(R.string.font_missing)
            return
        }
        // A library without the host's entry points (its crate has no `framebind_android::app!`)
        // loads, and fails here: treated as a failed start, as 0 is. The host values (folders,
        // version, device, accent) go in the same call, so the app's first screen reads them.
        host = try {
            HostValues.create(this, fontPath)
        } catch (e: UnsatisfiedLinkError) {
            0L
        }
        if (host == 0L) {
            // The font file or the app itself failed; Rust logs which (font_error=… or
            // render_error=AppInit), so the message stays generic. A missing entry point is
            // not logged.
            showMessage(R.string.app_failed)
            return
        }
        // The app's pictures in the APK's assets/ folder are read through this, from Rust. A
        // library built without the entry point throws here: its pictures from assets then fail
        // (`ImageError::Unavailable`), and the app runs on.
        try {
            RustBridge.nativeSetAssets(host, assets)
        } catch (e: UnsatisfiedLinkError) {
            // Nothing to hand over to; Kotlin never logs.
        }
        // Frames come from Rust's vsync callback where it exists (API 33 and later), so each
        // frame's present can ask for the time of its vsync; older phones keep Java's.
        frames.rustVsync = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && try {
            RustBridge.nativeVsyncStart(host, this)
        } catch (e: UnsatisfiedLinkError) {
            false
        }
        if (frames.rustVsync) timedVsync = TimedVsync(::timedFrame)
        val view = HostView(this, { host }, { wanted -> scheduleFrame(wanted) })
        // The renderer draws into the window's own surface; the callbacks below come from the
        // window. Only now that the host exists (the messages above need the view hierarchy to
        // draw), and before the window is shown, which is the last moment the window reads it.
        window.takeSurface(this)
        // Edge to edge on every version (see edgeToEdge). The page keeps its content off the
        // bars. The keyboard counts as a bottom inset, so the page shrinks above it and the
        // focused field's scroll view keeps the caret in sight. The keyboard's own height goes
        // to Rust too, so the app can tell it from the bars.
        edgeToEdge()
        view.setOnApplyWindowInsetsListener { _, insets ->
            val bars = insets.getInsets(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
            val ime = insets.getInsets(WindowInsets.Type.ime())
            imeVisible = insets.isVisible(WindowInsets.Type.ime())
            if (host != 0L) {
                val bottom = maxOf(bars.bottom, ime.bottom)
                // Both calls run: either may change what the app shows.
                val inset = RustBridge.nativeInsets(host, bars.left, bars.top, bars.right, bottom)
                val keyboard = RustBridge.nativeKeyboardInset(host, ime.bottom)
                scheduleFrame(inset || keyboard)
            }
            insets
        }
        setContentView(view)
        // The keyboard binds to the focused view.
        view.requestFocus()
        this.view = view
        applyConfig(resources.configuration)
        // Before the first frame (onStart reads it again, as a change can come while stopped).
        syncPowerSaving()
        syncReduceMotion()
        startPlugins()
    }

    /**
     * Attaches the plugins and starts their pump in one step: Rust holds the calls the app made
     * at start-up until now and sends them at once, so each must find its plugin attached.
     * Always started, with no plugins too: the pump answers a call for a channel nobody serves.
     */
    private fun startPlugins() {
        val handler = Handler(Looper.getMainLooper())
        val onMain = Executor { handler.post(it) }
        pluginBridge = PluginBridge.start(plugins, onMain, null, ActivityPlatform()) {
            val handle = RustBridge.nativePluginBridge(host)
            if (handle == 0L) null else JniRustPluginQueue(handle) { host }
        }
    }

    /**
     * Before `nativeDestroy`, once (the field is cleared): closes the queue, joins the pump,
     * detaches the plugins and releases the handle. Called from every path that destroys the
     * host.
     */
    private fun shutdownPlugins() {
        val bridge = pluginBridge ?: return
        pluginBridge = null
        bridge.shutdown()
    }

    /** What the plugin bridge needs from the activity; main thread only, but [isGranted]. */
    private inner class ActivityPlatform : PluginPlatform {
        override val activity: Activity
            get() = this@HostActivity

        // As after every other native call: the frame, the back callback, the requests. A
        // delivery that ran nothing (`frameWanted` is false) asks for no further delivery:
        // without a surface each would post the next for ever.
        override fun delivered(frameWanted: Boolean) {
            quietDelivery = !frameWanted
            try {
                scheduleFrame(frameWanted)
            } finally {
                quietDelivery = false
            }
        }

        override fun requestPermission(permission: String, requestCode: Int) {
            if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
                pluginBridge?.onPermissionResult(requestCode, true)
            } else {
                requestPermissions(arrayOf(permission), requestCode)
            }
        }

        override fun startForResult(intent: Intent, requestCode: Int) {
            try {
                startActivityForResult(intent, requestCode)
            } catch (e: ActivityNotFoundException) {
                // Nothing on the phone handles it: answered as cancelled, not a crash.
                pluginBridge?.onActivityResult(requestCode, RESULT_CANCELED, null)
            }
        }

        // Any thread: the package manager's check is.
        override fun isGranted(permission: String) =
            checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

        override fun showsRationale(permission: String) =
            shouldShowRequestPermissionRationale(permission)

        override fun declaredPermissions() = requestedPermissions(this@HostActivity)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<String>,
        grantResults: IntArray,
    ) {
        // Empty results: the request was interrupted, which counts as declined.
        val granted =
            grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
        if (pluginBridge?.onPermissionResult(requestCode, granted) != true) {
            super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (pluginBridge?.onActivityResult(requestCode, resultCode, data) != true) {
            super.onActivityResult(requestCode, resultCode, data)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        SavedAutofill.remove(outState)
        if (graphicsFailed) outState.putBoolean(STATE_GRAPHICS_FAILED, true)
    }

    // configChanges includes uiMode, fontScale and fontWeightAdjustment, so a system theme
    // switch, a new text size or bold text arrives here instead of recreating the Activity. A
    // hardware keyboard connected or removed arrives here too and needs nothing: the soft
    // keyboard's space comes as an inset, and a keyboard restart as a new input connection.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applyConfig(newConfig)
    }

    // Going to the background masks a revealed password again, then wipes what was shown, and
    // the host draws nothing until the return (see `Host::foreground`); plugin work goes on
    // through posted deliveries meanwhile ([PluginDelivery]).
    override fun onStart() {
        super.onStart()
        started = true
        if (host != 0L) {
            // Registered while started only; a change missed while stopped is read now.
            if (powerReceiver == null) {
                powerReceiver = PowerSaving.register(this) { syncPowerSaving() }
            }
            if (motionObserver == null) {
                motionObserver = ReduceMotion.register(this) { syncReduceMotion() }
            }
            syncPowerSaving()
            syncReduceMotion()
            RustBridge.nativeForeground(host, true)
            scheduleFrame(true)
            pluginBridge?.foreground(true)
        }
    }

    override fun onStop() {
        started = false
        powerReceiver?.let { PowerSaving.unregister(this, it) }
        powerReceiver = null
        motionObserver?.let { ReduceMotion.unregister(this, it) }
        motionObserver = null
        if (host != 0L) {
            RustBridge.nativeForeground(host, false)
            scheduleFrame(true)
            pluginBridge?.foreground(false)
        }
        super.onStop()
    }

    override fun onResume() {
        super.onResume()
        Clipboard.clearExpired(this, windowFocused = false)
        // `Env::lifecycle` reads `Active` again (a dialog or the recent apps went).
        if (host != 0L) scheduleFrame(RustBridge.nativeActive(host, true))
    }

    // Under memory pressure the laid-out text goes (it holds what was shown); Rust decides
    // which levels count. Merely leaving the screen keeps it.
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (host != 0L) scheduleFrame(RustBridge.nativeTrimMemory(host, level))
    }

    override fun onPause() {
        // A press left open would keep asking for frames.
        cancelTouch()
        // `Env::lifecycle` reads `Inactive` while a dialog or the recent apps cover the app.
        if (host != 0L) scheduleFrame(RustBridge.nativeActive(host, false))
        super.onPause()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            // The clipboard can be read only with the focus, which may come after onResume.
            Clipboard.clearExpired(this, windowFocused = true)
        } else {
            cancelTouch()
        }
    }

    /**
     * Hardware keys go to the UI first, whether or not a field is focused: Tab moves the focus
     * (from nothing focused too), the arrows and a D-pad move it, Enter, Space and the D-pad
     * centre click, Menu and Shift+F10 open a context menu. Repeats of a held key are marked,
     * so a held Enter clicks once. What the UI does not handle (Back, Escape unless a key claim
     * in the app takes it, any key while nothing is focusable) goes on to the platform; an
     * Escape the app takes gets no Back from the platform after it. A D-pad's centre in a field shows the
     * keyboard, as Android's `TextView` does. A key marked `FLAG_SOFT_KEYBOARD` came from the
     * keyboard, which [RustInputConnection] already offered to the UI (as a soft key) and
     * passed on here because it was not taken: it goes straight to the platform. A dead key
     * goes to Rust as it came, which composes it with the next key; a key after a held accent
     * may want a frame (the accent went in) and still go on to the platform (Escape).
     */
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (host != 0L && (event.flags and KeyEvent.FLAG_SOFT_KEYBOARD) == 0) {
            val result = RustBridge.nativeKey(
                host, keyCode, event.metaState, event.getUnicodeChar(event.metaState),
                event.repeatCount > 0, false,
            )
            scheduleFrame((result and RustBridge.KEY_FRAME) != 0)
            if ((result and RustBridge.KEY_HANDLED) != 0) return true
            if (keyCode == KeyEvent.KEYCODE_DPAD_CENTER &&
                RustBridge.nativeEditorInfo(host, editorInfo)
            ) {
                val view = view
                val imm = getSystemService(InputMethodManager::class.java)
                if (view != null && imm != null) {
                    view.requestFocus()
                    imm.showSoftInput(view, 0)
                    return true
                }
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onDestroy() {
        stopFrames()
        // Before super, which would save the session of an activity that finishes.
        view?.hostAutofill?.end()
        flings.stopAll()
        finishDrawnReports()
        // configChanges keeps the Activity across rotation, theme and text-size changes; any
        // other change recreates it and comes through here like a real destroy.
        shutdownPlugins()
        if (host != 0L) {
            RustBridge.nativeDestroy(host)
            host = 0L
        }
        syncBack()
        super.onDestroy()
    }

    /**
     * API 30–32 only: from API 33, `enableOnBackInvokedCallback` sends back to the callback
     * from [syncBack] instead. Rust says whether a screen popped; otherwise the system's default
     * (the app leaves).
     */
    @Suppress("OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        if (!sendBack(BACK_INVOKED, 0f, EDGE_NONE)) systemBack()
    }

    @Suppress("DEPRECATION")
    private fun systemBack() {
        super.onBackPressed()
    }

    /** Sends one back event. The UI may start moving, so a frame is asked for either way. */
    private fun sendBack(kind: Int, fraction: Float, edge: Int): Boolean {
        if (host == 0L) return false
        val handled = RustBridge.nativeBack(host, kind, fraction, edge)
        scheduleFrame(true)
        return handled
    }

    /**
     * API 33+: registers the back callback while the UI has a screen to pop, and removes it
     * otherwise, so a back on the root screen goes straight to the system (with its
     * back-to-home animation). Called after every call into the host, from [scheduleFrame].
     */
    private fun syncBack() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val wanted = host != 0L && RustBridge.nativeCanGoBack(host)
        if (wanted != backRegistered) setBackRegistered(wanted)
    }

    @TargetApi(Build.VERSION_CODES.TIRAMISU)
    private fun setBackRegistered(registered: Boolean) {
        val callback = backCallback as OnBackInvokedCallback?
            ?: newBackCallback().also { backCallback = it }
        if (registered) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                callback,
            )
        } else {
            onBackInvokedDispatcher.unregisterOnBackInvokedCallback(callback)
        }
        backRegistered = registered
    }

    /** API 34+: the whole predictive gesture. API 33: the back alone. */
    @TargetApi(Build.VERSION_CODES.TIRAMISU)
    private fun newBackCallback(): OnBackInvokedCallback =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            newBackAnimationCallback()
        } else {
            OnBackInvokedCallback { invokeBack() }
        }

    @TargetApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private fun newBackAnimationCallback(): OnBackInvokedCallback =
        object : OnBackAnimationCallback {
            override fun onBackStarted(backEvent: BackEvent) {
                // The edge as is: EDGE_LEFT, EDGE_RIGHT, or EDGE_NONE (API 36, 3-button
                // navigation); Rust treats any other value as none.
                sendBack(BACK_STARTED, backEvent.progress, backEvent.swipeEdge)
            }

            override fun onBackProgressed(backEvent: BackEvent) {
                sendBack(BACK_PROGRESS, backEvent.progress, backEvent.swipeEdge)
            }

            override fun onBackCancelled() {
                sendBack(BACK_CANCELLED, 0f, EDGE_NONE)
            }

            override fun onBackInvoked() {
                invokeBack()
            }
        }

    /**
     * A back from the callback. The callback is registered only while Rust can pop, but if
     * that changed since, the back gets the system's default instead of being lost.
     */
    private fun invokeBack() {
        if (!sendBack(BACK_INVOKED, 0f, EDGE_NONE)) systemBack()
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        if (host == 0L) return
        val frame = holder.surfaceFrame
        val created =
            RustBridge.nativeSurfaceCreated(host, holder.surface, frame.width(), frame.height())
        if (!created) {
            rendererFailed()
            return
        }
        hasSurface = true
        requestFrame()
    }

    /**
     * The size changed, or the surface was replaced while valid: the window then reports a
     * change only, with the same `Surface` over a new native window, and Rust moves to that
     * window (see `nativeSurfaceChanged`). A change with no surface drawn to yet (no
     * `surfaceCreated`, see the class comment on `configChanges`) starts drawing as a creation
     * would.
     */
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        followSurface(holder, width, height)
    }

    /** [surfaceChanged]'s work, also for a redraw request that comes before any surface. */
    private fun followSurface(holder: SurfaceHolder, width: Int, height: Int) {
        if (host == 0L) return
        if (!RustBridge.nativeSurfaceChanged(host, holder.surface, width, height)) {
            rendererFailed()
            return
        }
        hasSurface = true
        requestFrame()
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        hasSurface = false
        cancelTouch()
        stopFrames()
        if (host != 0L) RustBridge.nativeSurfaceDestroyed(host)
        // No frame comes for them now; the window must not wait for one.
        finishDrawnReports()
    }

    /**
     * The renderer could not start on the window's surface. The window's surface is taken, so
     * a view put in it would never be drawn: the activity is recreated in a new window, and
     * the new instance shows the message (onCreate, from the saved state). Posted, not run
     * inside the SurfaceHolder callback.
     */
    private fun rendererFailed() {
        hasSurface = false
        stopFrames()
        shutdownPlugins()
        RustBridge.nativeDestroy(host)
        host = 0L
        graphicsFailed = true
        finishDrawnReports()
        window.decorView.post {
            if (!isDestroyed) recreate()
        }
    }

    /**
     * The window waits for a drawn frame before it is shown, resized or rotated: it calls this
     * and shows the window once [drawingFinished] runs. The frame is built and handed to the
     * render thread now, and [drawingFinished] runs once the renderer has presented that frame
     * or a newer one (`nativePresentedFrames`, checked at each vsync), so the window is never
     * revealed over a surface without it. A renderer that stopped presents nothing more and
     * answers at once; a frame that never comes (a lost device, a driver that hangs) is not
     * waited for longer than [REPORT_TIMEOUT_MS].
     *
     * Nothing here blocks the main thread, so it cannot deadlock against the render thread.
     * Every report runs exactly once: with its frame, at the time limit, or as soon as there
     * is no surface or host to draw it (surfaceDestroyed, a failed renderer, onDestroy).
     */
    override fun surfaceRedrawNeededAsync(holder: SurfaceHolder, drawingFinished: Runnable) {
        // A window kept for a recreated activity may ask before any surfaceCreated (see the
        // class comment on configChanges): its surface is drawn to from here.
        if (host != 0L && !hasSurface && holder.surface.isValid) {
            val frame = holder.surfaceFrame
            followSurface(holder, frame.width(), frame.height())
        }
        if (host == 0L || !hasSurface) {
            drawingFinished.run()
            return
        }
        handOver()
        drawnReports.add(drawingFinished)
        // Every waiting report waits for the frame handed over last; the time limit stays the
        // oldest report's.
        reportFrame = RustBridge.nativeSubmittedFrames(host)
        if (reportDeadline == 0L) reportDeadline = SystemClock.uptimeMillis() + REPORT_TIMEOUT_MS
        checkDrawnReports()
    }

    /**
     * Below Android 8 only: from API 26 the window calls [surfaceRedrawNeededAsync] instead, so
     * this never runs on the host's minSdk (30). The interface requires it; it hands a frame
     * over at once.
     */
    override fun surfaceRedrawNeeded(holder: SurfaceHolder) {
        handOver()
    }

    /**
     * Builds a frame now instead of at the next vsync and hands it to the render thread.
     * `System.nanoTime` is Choreographer's clock; the next vsync's frame time can be a little
     * older, which the UI treats as no time passing. Called from inside the window's draw, so
     * it does none of the work that follows a frame (the keyboard and clipboard requests, the
     * accessibility events, the back callback): the vsync frame it asks for does that.
     */
    private fun handOver() {
        if (host == 0L || !hasSurface) return
        RustBridge.nativeFrame(host, System.nanoTime())
        requestFrame()
    }

    /**
     * Runs the waiting "drawn" reports once their frame is presented, nothing will be, or the
     * time limit passed; otherwise looks again at the next vsync.
     */
    private fun checkDrawnReports() {
        if (drawnReports.isEmpty()) return
        val presented = host == 0L || !hasSurface ||
            RustBridge.nativePresentedFrames(host) >= reportFrame
        if (presented || SystemClock.uptimeMillis() >= reportDeadline) {
            finishDrawnReports()
        } else if (!reportPosted) {
            reportPosted = true
            Choreographer.getInstance().postFrameCallback(reportCheck)
        }
    }

    /** Runs every waiting "drawn" report once and stops the wait for them. */
    private fun finishDrawnReports() {
        if (reportPosted) {
            Choreographer.getInstance().removeFrameCallback(reportCheck)
            reportPosted = false
        }
        reportDeadline = 0L
        if (drawnReports.isEmpty()) return
        val reports = drawnReports.toList()
        drawnReports.clear()
        reports.forEach { it.run() }
    }

    /**
     * Sends every pointer with its id, tool type and the event time (uptime ns, the clock the
     * frame times use); the UI decides which pointers count. A move also sends the samples
     * batched into it (`getHistorical*`), oldest first and each with its own time, before the
     * current ones, so velocity sees every sample.
     */
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (host == 0L) return false
        var wanted = false
        frames.onTouch(event.actionMasked)
        val timeNanos = eventTimeNanos(event)
        when (val action = event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN,
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val i = event.actionIndex
                wanted = RustBridge.nativeTouch(
                    host, action, event.getPointerId(i), event.getToolType(i), event.getX(i),
                    event.getY(i), timeNanos, event.flags,
                )
            }
            MotionEvent.ACTION_MOVE -> {
                // Sample by sample, then pointer by pointer, so times never go backwards.
                for (h in 0 until event.historySize) {
                    val historicalNanos = historicalEventTimeNanos(event, h)
                    for (i in 0 until event.pointerCount) {
                        if (RustBridge.nativeTouch(
                                host, action, event.getPointerId(i), event.getToolType(i),
                                event.getHistoricalX(i, h), event.getHistoricalY(i, h),
                                historicalNanos, event.flags,
                            )
                        ) {
                            wanted = true
                        }
                    }
                }
                for (i in 0 until event.pointerCount) {
                    if (RustBridge.nativeTouch(
                            host, action, event.getPointerId(i), event.getToolType(i),
                            event.getX(i), event.getY(i), timeNanos, event.flags,
                        )
                    ) {
                        wanted = true
                    }
                }
            }
            MotionEvent.ACTION_CANCEL -> wanted = RustBridge.nativeTouch(
                host, action, 0, MotionEvent.TOOL_TYPE_UNKNOWN, 0f, 0f, timeNanos, event.flags,
            )
        }
        scheduleFrame(wanted)
        return true
    }

    /**
     * Hides other apps' (non-system) overlay windows while this activity is in front, on Android
     * 12 and later when the app declares `HIDE_OVERLAY_WINDOWS` (a normal permission, granted at
     * install). `Window.setHideOverlayWindows` throws `SecurityException` without it, so the
     * grant is read first. Without the permission nothing changes: Rust still drops the touches
     * an overlay covers. Runs on the main thread, from `onCreate`.
     */
    private fun hideOverlayWindows() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        val granted = checkSelfPermission(Manifest.permission.HIDE_OVERLAY_WINDOWS) ==
            PackageManager.PERMISSION_GRANTED
        if (granted) window.setHideOverlayWindows(true)
    }

    /** The event time in ns: exact from API 34, the ms time × 1 000 000 before it. */
    private fun eventTimeNanos(event: MotionEvent): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            event.eventTimeNanos
        } else {
            event.eventTime * 1_000_000L
        }

    /** Historical sample `h`'s time in ns, as [eventTimeNanos]. */
    private fun historicalEventTimeNanos(event: MotionEvent, h: Int): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            event.getHistoricalEventTimeNanos(h)
        } else {
            event.getHistoricalEventTime(h) * 1_000_000L
        }

    private fun cancelTouch() {
        if (host == 0L) return
        val timeNanos = SystemClock.uptimeMillis() * 1_000_000L
        scheduleFrame(
            RustBridge.nativeTouch(
                host, MotionEvent.ACTION_CANCEL, 0, MotionEvent.TOOL_TYPE_UNKNOWN, 0f, 0f,
                timeNanos, 0,
            ),
        )
    }

    /**
     * Tells the UI whether to use less ([PowerSaving]); Rust writes only a change, and a change
     * asks for a frame so what reads the value is redrawn.
     */
    private fun syncPowerSaving() {
        if (host == 0L) return
        scheduleFrame(RustBridge.nativePowerSaving(host, PowerSaving.read(this)))
    }

    /**
     * Tells the UI whether the user turned animations off ([ReduceMotion]); Rust writes only a
     * change, and a change asks for a frame so what reads the value is redrawn.
     */
    private fun syncReduceMotion() {
        if (host == 0L) return
        scheduleFrame(RustBridge.nativeReduceMotion(host, ReduceMotion.read(this)))
    }

    private fun applyConfig(config: Configuration) {
        val density = resources.displayMetrics.density
        // Before the host check, so the first density is the one at start.
        flings.useDensity(density)
        if (host == 0L) return
        val dark =
            (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        val configChanged = RustBridge.nativeConfig(
            host, density, config.fontScale, fontWeightAdjustment(config), dark,
        )
        val vc = ViewConfiguration.get(this)
        val flingChanged = RustBridge.nativeFlingConfig(
            host,
            enabled = true,
            minPx = vc.scaledMinimumFlingVelocity,
            maxPx = vc.scaledMaximumFlingVelocity,
        )
        // A language change arrives here too (`locale|layoutDirection` in `configChanges`); Rust
        // reads the locale itself. The accent follows the wallpaper's palette.
        val localeChanged = RustBridge.nativeLocale(host)
        val accentChanged = HostValues.syncAccent(host, this)
        scheduleFrame(configChanged || flingChanged || localeChanged || accentChanged)
        syncBarIcons()
    }

    /** Bold text: `Configuration.fontWeightAdjustment` (Android 12 and later), 0 when unset. */
    private fun fontWeightAdjustment(config: Configuration): Int {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return 0
        val adjustment = config.fontWeightAdjustment
        return if (adjustment == Configuration.FONT_WEIGHT_ADJUSTMENT_UNDEFINED) 0 else adjustment
    }

    /**
     * The bars sit over the page (edge to edge on every version, see [edgeToEdge]), with no
     * background of their own (the window's view hierarchy, which drew one below Android 15,
     * draws nothing), so their icons follow the page: light on a dark page, dark on a light
     * one. Rust says which from the last frame's background, the page's own theme choice
     * included, and the system's setting before the first frame. Changed only when it changes.
     */
    private fun syncBarIcons() {
        if (host == 0L) return
        val dark = RustBridge.nativePageDark(host)
        if (dark == barsDark) return
        barsDark = dark
        val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
            WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (dark) 0 else mask, mask)
    }

    /**
     * [timedVsync]'s frame: keeps its present time for the frame, as Rust's callback does for
     * its own, then draws.
     */
    private fun timedFrame(frameTimeNanos: Long, presentNanos: Long, nextPresentNanos: Long) {
        if (host != 0L) {
            RustBridge.nativeVsyncTimes(host, frameTimeNanos, presentNanos, nextPresentNanos)
        }
        doFrame(frameTimeNanos)
    }

    /**
     * The frame callback, from Java's choreographer (a delayed deadline post, every frame while
     * a finger is down, through [timedFrame], and every frame below API 33) and from Rust's
     * vsync callback (`nativePostVsync`, through the interface). Rust's callback and
     * [timedFrame] keep the frame's present time first, and `nativeFrame` gives it to the
     * frame. A vsync that already had its frame draws nothing and asks for the next one.
     */
    override fun doFrame(frameTimeNanos: Long) {
        val first = frames.onFrame(frameTimeNanos)
        if (host != 0L && hasSurface) {
            if (!first) {
                requestFrame()
                return
            }
            if (flings.active) {
                val n = flings.sample(frameTimeNanos, flingOut)
                if (n > 0) RustBridge.nativeFlingSamples(host, frameTimeNanos, flingOut, n)
            }
            val wanted = RustBridge.nativeFrame(host, frameTimeNanos)
            syncBarIcons()
            scheduleFrame(wanted)
        }
    }

    /**
     * After a native call: the back callback follows whether the UI can go back ([syncBack]),
     * then the next vsync when it wanted a frame, otherwise a frame at the UI's next timer
     * deadline, if it has one. Timers fire only in frames, and the UI asks for the
     * vsync itself once a deadline is within a frame, so one delayed callback per deadline is
     * enough; when the callback runs a little early, that frame asks for the next one. Two
     * deadlines get no such lead: a sleeping ticker's wake time (a stepped animation) and the
     * end of a press's delay inside a scrollable (a finger held on a list row). A frame that
     * comes before either draws nothing and wants no next one, so the deadline is asked for
     * again here and a new delayed callback posted. Last, the accessibility events the call
     * (or the frame) queued are raised.
     *
     * Without a surface, or while stopped (the host draws nothing in the background), no frame
     * comes, and frames are what run plugin work queued by a call into the app (a call Rust
     * refused at once, as over its limit or after close, is answered through that queue): so
     * one plugin delivery is posted instead, except after a delivery that ran nothing, which
     * would only post the next ([PluginDelivery]).
     */
    private fun scheduleFrame(wanted: Boolean) {
        syncBack()
        if (wanted) requestFrame() else requestDeadlineFrame()
        if (PluginDelivery.posts(hasSurface, started, quietDelivery)) pluginBridge?.deliverSoon()
        drainRequests()
        view?.flushAccessibility()
    }

    /**
     * Carries out the requests the UI queued (the keyboard, the clipboard, flings to start or
     * stop, the host actions of [PlatformActions]), oldest first, then those Rust makes for
     * Android's autofill ([HostAutofill]). Called after every native
     * call, from [scheduleFrame].
     */
    private fun drainRequests() {
        if (draining) return
        draining = true
        try {
            while (host != 0L) {
                request[0] = REQUEST_NONE.toLong()
                val text = RustBridge.nativeTakeRequest(host, request)
                if (request[0] == REQUEST_NONE.toLong()) break
                handleRequest(request[0].toInt(), text)
            }
        } finally {
            draining = false
        }
    }

    private fun handleRequest(kind: Int, text: String?) {
        // Before the returns below: a fling needs neither the view nor the input-method manager.
        when (kind) {
            REQUEST_FLING_START -> {
                flings.start(
                    request[SLOT_FLING_ID], request[SLOT_FLING_SPEED_PX], request[SLOT_FLING_AXIS],
                    request[SLOT_FLING_UP_NS],
                )
                return
            }
            REQUEST_FLING_STOP -> { flings.stop(request[SLOT_FLING_ID]); return }
        }
        val view = view ?: return
        // The host actions: a start waits for a started activity, else it is dropped.
        if (!PlatformActions.runs(kind, started)) return
        when (kind) {
            REQUEST_OPEN_URL -> { PlatformActions.openUrl(this, view, text); return }
            REQUEST_SHARE_TEXT -> { PlatformActions.shareText(this, view, text); return }
            REQUEST_HAPTIC -> { PlatformActions.haptic(view, request[SLOT_HAPTIC_KIND]); return }
            REQUEST_OPEN_APP_SETTINGS -> { PlatformActions.openAppSettings(this, view); return }
            REQUEST_AUTOFILL_ENTER -> {
                view.hostAutofill.enter(request[SLOT_AUTOFILL_ID].toInt())
                return
            }
            REQUEST_AUTOFILL_EXIT -> {
                view.hostAutofill.exit(request[SLOT_AUTOFILL_ID].toInt())
                return
            }
            REQUEST_AUTOFILL_CANCEL -> { view.hostAutofill.end(); return }
        }
        val imm = getSystemService(InputMethodManager::class.java) ?: return
        when (kind) {
            REQUEST_START_INPUT, REQUEST_RESTART_INPUT -> {
                view.requestFocus()
                imm.restartInput(view)
                val focusMoved = kind == REQUEST_START_INPUT
                if (InputStart.showsKeyboard(focusMoved, imeVisible)) imm.showSoftInput(view, 0)
            }
            REQUEST_SHOW_KEYBOARD -> {
                view.requestFocus()
                imm.showSoftInput(view, 0)
            }
            REQUEST_HIDE_KEYBOARD -> imm.hideSoftInputFromWindow(view.windowToken, 0)
            REQUEST_SELECTION_CHANGED -> imm.updateSelection(
                view,
                request[SLOT_SELECTION_START].toInt(),
                request[SLOT_SELECTION_END].toInt(),
                request[SLOT_COMPOSING_START].toInt(),
                request[SLOT_COMPOSING_END].toInt(),
            )
            REQUEST_COPY -> {
                val serial = request[SLOT_COPY_SERIAL]
                val sensitive = request[SLOT_COPY_SENSITIVE] == 1L
                // Only a copy the clipboard took is confirmed: a cut's text goes then. A refused
                // one (too large, or a secret below API 33) gets the paste refusal's buzz.
                if (text != null) {
                    if (!Clipboard.copy(this, text, sensitive, serial)) {
                        PlatformActions.refuse(view)
                    } else if (host != 0L) {
                        scheduleFrame(RustBridge.nativeCopied(host, serial))
                    }
                }
            }
            REQUEST_CLEAR_CLIPBOARD ->
                Clipboard.clearIfOurs(this, request[SLOT_CLEAR_CLIPBOARD_SERIAL])
            REQUEST_PASTE -> when (val clip = Clipboard.text(this)) {
                is Clipboard.Paste.Text -> if (host != 0L) {
                    val taken = RustBridge.nativePaste(host, clip.text)
                    if (!taken) PlatformActions.refuse(view)
                    scheduleFrame(taken)
                }
                Clipboard.Paste.Refused -> PlatformActions.refuse(view)
                Clipboard.Paste.Empty -> {}
            }
        }
    }

    /**
     * Posts one frame callback for the next vsync; none are posted while the scene is idle.
     * Through Rust where `rustVsync` says so, else (or when Rust cannot post) through Java. A
     * frame callback that is still pending here is a delayed Java one: it is replaced.
     */
    private fun requestFrame() = frames.requestFrame(hasSurface)

    /** Posts (or moves) one frame callback for the next timer deadline, or removes it. */
    private fun requestDeadlineFrame() =
        frames.requestDeadlineFrame(host != 0L, hasSurface, deadlineDelayMs)

    /** Kept, not made for each call: every frame and touch that wants no frame asks. */
    private val deadlineDelayMs: () -> Long? = {
        val deadline = RustBridge.nativeNextDeadlineNanos(host)
        if (deadline < 0) {
            null
        } else {
            // Rounded up to whole ms, and capped: a far deadline (a timer of hours, or an
            // infinite one) wakes once a minute and asks again, instead of overflowing the
            // delay.
            val remaining = deadline - System.nanoTime()
            if (remaining <= 0) 0L else minOf(remaining / 1_000_000L + 1, MAX_DEADLINE_DELAY_MS)
        }
    }

    /** A posted vsync callback of Rust's cannot be removed: it arrives and does nothing. */
    private fun stopFrames() = frames.stop()

    /**
     * Lays the page out edge to edge, as Android 15 and later do by themselves (16 always, 15
     * unless the theme opts out): the view covers the whole window, as the surface does, so
     * touches, accessibility bounds and the surface share one origin, and every inset reaches
     * the view's listener unconsumed. Deprecated from API 35 for that reason; still needed for
     * API 30 to 34, and for a theme that opts out on 35.
     */
    @Suppress("DEPRECATION")
    private fun edgeToEdge() {
        window.setDecorFitsSystemWindows(false)
    }

    /**
     * Replaces the content with a message, for a start that failed. Only from a path that has
     * not taken the window's surface, so the view hierarchy draws it (in software: the host's
     * activity is not hardware accelerated).
     */
    private fun showMessage(text: Int) {
        val view = TextView(this)
        view.setText(text)
        view.setPadding(48, 48, 48, 48)
        // Android 15 and later lay every window out edge to edge: the message stays off the bars.
        view.setOnApplyWindowInsetsListener { v, insets ->
            val bars = insets.getInsets(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
            v.setPadding(48 + bars.left, 48 + bars.top, 48 + bars.right, 48 + bars.bottom)
            insets
        }
        setContentView(view)
    }

    companion object {
        private const val MAX_DEADLINE_DELAY_MS = 60_000L

        /**
         * The longest the window waits for its frame to be presented (see
         * [surfaceRedrawNeededAsync]): far beyond a cold first frame or a swapchain rebuilt
         * for a rotation, short enough that a renderer that hangs does not hold the window.
         */
        private const val REPORT_TIMEOUT_MS = 500L

        /** The saved-state key for [graphicsFailed]. */
        private const val STATE_GRAPHICS_FAILED = "framebind.host.graphicsFailed"

        // The codes, slots and haptic numbers below cross JNI. Their Rust twins are in
        // `framebind-android`'s `host/mod.rs` (`BACK_*`, `EDGE_NONE`) and `ime/request.rs` (the
        // rest), under the same names; both sides' tests read one shared list of them,
        // `src/test/resources/request-and-back-codes.txt`. Internal so that test reads them.

        /** `nativeBack` kinds. */
        internal const val BACK_STARTED = 0
        internal const val BACK_PROGRESS = 1
        internal const val BACK_CANCELLED = 2
        internal const val BACK_INVOKED = 3

        /** `BackEvent.EDGE_NONE`'s value (API 36), for events that carry no edge. */
        internal const val EDGE_NONE = 2

        /** The length of `nativeTakeRequest`'s array: the kind, then four numbers. */
        internal const val REQUEST_ARRAY_LENGTH = 5

        /** `nativeTakeRequest` kinds, the array's slot 0. */
        internal const val REQUEST_NONE = -1
        internal const val REQUEST_START_INPUT = 0
        internal const val REQUEST_HIDE_KEYBOARD = 1
        internal const val REQUEST_SELECTION_CHANGED = 2
        internal const val REQUEST_COPY = 3
        internal const val REQUEST_CLEAR_CLIPBOARD = 4
        internal const val REQUEST_PASTE = 5
        internal const val REQUEST_SHOW_KEYBOARD = 6
        internal const val REQUEST_FLING_START = 7
        internal const val REQUEST_FLING_STOP = 8
        internal const val REQUEST_RESTART_INPUT = 9

        /**
         * The host actions: open a link and share a text (each with its text), play a haptic
         * ([SLOT_HAPTIC_KIND]), open the app's settings page.
         */
        internal const val REQUEST_OPEN_URL = 10
        internal const val REQUEST_SHARE_TEXT = 11
        internal const val REQUEST_HAPTIC = 12
        internal const val REQUEST_OPEN_APP_SETTINGS = 13

        /**
         * For Android's autofill ([HostAutofill]): the user is in a hinted field, left it or began
         * to type in it ([SLOT_AUTOFILL_ID]), and the form has gone.
         */
        internal const val REQUEST_AUTOFILL_ENTER = 14
        internal const val REQUEST_AUTOFILL_EXIT = 15
        internal const val REQUEST_AUTOFILL_CANCEL = 16

        /**
         * Slots of the request array, by kind. Start input, restart input and selection
         * changed: the selection and the composing range in UTF-16 units (-1 and -1 without
         * one).
         */
        internal const val SLOT_SELECTION_START = 1
        internal const val SLOT_SELECTION_END = 2
        internal const val SLOT_COMPOSING_START = 3
        internal const val SLOT_COMPOSING_END = 4

        /** Copy: 1 when the text is sensitive, and the copy's serial. */
        internal const val SLOT_COPY_SENSITIVE = 1
        internal const val SLOT_COPY_SERIAL = 2

        /** Clear clipboard: the serial of the copy to clear. */
        internal const val SLOT_CLEAR_CLIPBOARD_SERIAL = 2

        /**
         * Fling start: the id, the speed in px/s, the axis and the time of the finger `Up` in ns
         * (0 for none). Fling stop: the id.
         */
        internal const val SLOT_FLING_ID = 1
        internal const val SLOT_FLING_SPEED_PX = 2
        internal const val SLOT_FLING_AXIS = 3
        internal const val SLOT_FLING_UP_NS = 4

        /** Haptic: the kind's number, one of the `HAPTIC_*` below. */
        internal const val SLOT_HAPTIC_KIND = 1

        /** Autofill enter and exit: the field's autofill id. */
        internal const val SLOT_AUTOFILL_ID = 1

        /** A haptic's kind numbers, one per Rust `Haptic` in its order. */
        internal const val HAPTIC_TAP = 0
        internal const val HAPTIC_LONG_PRESS = 1
        internal const val HAPTIC_SELECTION = 2
        internal const val HAPTIC_TOGGLE_ON = 3
        internal const val HAPTIC_TOGGLE_OFF = 4
        internal const val HAPTIC_CONFIRM = 5
        internal const val HAPTIC_REJECT = 6
        internal const val HAPTIC_THRESHOLD = 7

        private val FONT_PATHS = listOf(
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/RobotoStatic-Regular.ttf",
            "/system/fonts/NotoSans-Regular.ttf",
        )
    }
}
