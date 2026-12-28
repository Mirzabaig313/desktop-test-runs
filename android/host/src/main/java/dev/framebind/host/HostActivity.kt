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
 * The Activity that runs a Framebind app. Subclass it, name the app's native library in
 * [nativeLibrary] and declare the subclass in the manifest.
 *
 * The app draws into the window's own surface (`Window.takeSurface`), so views added to this
 * activity are never drawn. Everything here runs on the main thread.
 *
 * The manifest sets on the subclass:
 * - `android:hardwareAccelerated="false"`. Android's own renderer would draw nothing and still take
 *   about 10 MB.
 * - `android:configChanges` with at least `orientation|screenSize|smallestScreenSize|screenLayout`.
 *   Without them a resize recreates the activity in its old window, which can stay empty.
 * - `android:windowSoftInputMode="adjustResize"`, best with `stateHidden`: the keyboard then
 *   arrives as a bottom inset and the window does not pan.
 *
 * A debuggable build refuses to start without the first two.
 */
abstract class HostActivity : Activity(), SurfaceHolder.Callback2, Choreographer.FrameCallback {
    /** The app's native library, without `lib` and `.so`. */
    protected abstract val nativeLibrary: String

    /**
     * True allows screenshots and shows the app in the recent apps, by leaving out `FLAG_SECURE`.
     * Return true only in builds for testing.
     */
    protected open val allowScreenshots: Boolean
        get() = false

    /**
     * The app's plugins, read once in `onCreate`. The start fails with `IllegalStateException` when
     * a channel name is empty or used twice.
     *
     * Plugins own the request codes 0x7000 to 0xFFFF. Do not use them in a subclass, and call
     * `super` when you override `onActivityResult` or `onRequestPermissionsResult`.
     */
    protected open val plugins: List<Plugin>
        get() = emptyList()

    private var host = 0L
    private var hasSurface = false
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
     * Java's vsync callback with the present times, for frames while a finger is down. Null below
     * API 33 and where Rust runs no vsync callback.
     */
    private var timedVsync: TimedVsync? = null
    /** An `OnBackInvokedCallback`, typed `Any` because the class is missing below API 33. */
    private var backCallback: Any? = null
    private var backRegistered = false
    private var view: HostView? = null
    private var imeVisible = false
    /** A paste or a copy that [drainRequests] answers calls back into it. */
    private var draining = false
    private val request = LongArray(REQUEST_ARRAY_LENGTH)
    /** Null without a host, and after the shutdown. */
    private var pluginBridge: PluginBridge? = null
    /** The running plugin delivery had nothing to do, so [scheduleFrame] posts no other. */
    private var quietDelivery = false
    /** Between `onStart` and `onStop`. The host draws no frame while stopped. */
    private var started = false
    private val editorInfo = IntArray(4)
    /**
     * The renderer could not start on the window's surface. Saved with the instance state, for the
     * activity that replaces this one ([rendererFailed]).
     */
    private var graphicsFailed = false
    /** The window's "drawn" reports that wait for a frame ([surfaceRedrawNeededAsync]). */
    private val drawnReports = ArrayList<Runnable>()
    /** The number of the frame that [drawnReports] wait for. */
    private var reportFrame = 0L
    /** `SystemClock.uptimeMillis` at which [drawnReports] run anyway, 0 while none wait. */
    private var reportDeadline = 0L

    private var powerReceiver: BroadcastReceiver? = null
    private var motionObserver: ContentObserver? = null
    private var reportPosted = false
    private val reportCheck = Choreographer.FrameCallback {
        reportPosted = false
        checkDrawnReports()
    }
    /** Null before the bar icons are set for the first time. */
    private var barsDark: Boolean? = null
    private val flings = PlatformFlings(
        { OverScrollerFlingScroller(this) },
        MsClock(AnimationUtils::currentAnimationTimeMillis),
    )
    private val flingOut = FloatArray(PlatformFlings.MAX_SAMPLE_FLOATS)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ManifestCheck.verify(this)
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        // A library that is missing or does not load is a failed start with a message, not a crash.
        val loaded = try {
            System.loadLibrary(nativeLibrary)
            true
        } catch (e: UnsatisfiedLinkError) {
            false
        }
        // Set before the window has a surface, so no frame is ever drawn without it.
        if (!allowScreenshots) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE,
            )
        }
        // FLAG_SECURE limits content capture, but a build that allows screenshots does not have it.
        // A reboot resets this setting, so each start sets it again.
        getSystemService(ContentCaptureManager::class.java)?.setContentCaptureEnabled(false)
        hideOverlayWindows()
        // The activity this one replaces could not start the renderer. Only the message is shown.
        if (savedInstanceState?.getBoolean(STATE_GRAPHICS_FAILED) == true) {
            graphicsFailed = true
            showMessage(R.string.vulkan_unsupported)
            return
        }
        if (!loaded) {
            showMessage(R.string.app_failed)
            return
        }
        val fontPath = FONT_PATHS.firstOrNull { File(it).exists() }
        if (fontPath == null) {
            showMessage(R.string.font_missing)
            return
        }
        // A library without `framebind_android::app!` loads, and fails here.
        host = try {
            HostValues.create(this, fontPath)
        } catch (e: UnsatisfiedLinkError) {
            0L
        }
        if (host == 0L) {
            // Rust logs the cause, except for a missing entry point.
            showMessage(R.string.app_failed)
            return
        }
        // Without this entry point pictures from the APK's assets fail to load, and the app runs
        // on.
        try {
            RustBridge.nativeSetAssets(host, assets)
        } catch (e: UnsatisfiedLinkError) {
            // Pictures from assets report `ImageError::Unavailable`.
        }
        frames.rustVsync = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && try {
            RustBridge.nativeVsyncStart(host, this)
        } catch (e: UnsatisfiedLinkError) {
            false
        }
        if (frames.rustVsync) timedVsync = TimedVsync(::timedFrame)
        val view = HostView(this, { host }, { wanted -> scheduleFrame(wanted) })
        // Only after the last message above, since the view hierarchy no longer draws from here on.
        window.takeSurface(this)
        // The keyboard counts as a bottom inset, so the page shrinks above it. Rust also gets the
        // keyboard's height alone, to tell it from the bars.
        edgeToEdge()
        view.setOnApplyWindowInsetsListener { _, insets ->
            val bars = insets.getInsets(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
            val ime = insets.getInsets(WindowInsets.Type.ime())
            imeVisible = insets.isVisible(WindowInsets.Type.ime())
            if (host != 0L) {
                val bottom = maxOf(bars.bottom, ime.bottom)
                // Both calls have to run, so no `||` between them.
                val inset = RustBridge.nativeInsets(host, bars.left, bars.top, bars.right, bottom)
                val keyboard = RustBridge.nativeKeyboardInset(host, ime.bottom)
                scheduleFrame(inset || keyboard)
            }
            insets
        }
        setContentView(view)
        view.requestFocus()
        this.view = view
        applyConfig(resources.configuration)
        syncPowerSaving()
        syncReduceMotion()
        startPlugins()
    }

    /**
     * Attaches the plugins and starts their pump, also without plugins: the pump answers calls to a
     * channel that nobody serves. Rust holds the calls made at start-up until then.
     */
    private fun startPlugins() {
        val handler = Handler(Looper.getMainLooper())
        val onMain = Executor { handler.post(it) }
        pluginBridge = PluginBridge.start(plugins, onMain, null, ActivityPlatform()) {
            val handle = RustBridge.nativePluginBridge(host)
            if (handle == 0L) null else JniRustPluginQueue(handle) { host }
        }
    }

    /** Joins the pump thread and detaches the plugins. Must run before `nativeDestroy`. */
    private fun shutdownPlugins() {
        val bridge = pluginBridge ?: return
        pluginBridge = null
        bridge.shutdown()
    }

    /** Main thread only, except [isGranted]. */
    private inner class ActivityPlatform : PluginPlatform {
        override val activity: Activity
            get() = this@HostActivity

        // When nothing ran, no further delivery is asked for: without a surface each would post the
        // next for ever.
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
                pluginBridge?.onActivityResult(requestCode, RESULT_CANCELED, null)
            }
        }

        // Runs on any thread.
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
        // Empty results mean that the request was interrupted. That counts as declined.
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

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applyConfig(newConfig)
    }

    override fun onStart() {
        super.onStart()
        started = true
        if (host != 0L) {
            // A change while stopped was missed, so both are read again below.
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
        if (host != 0L) scheduleFrame(RustBridge.nativeActive(host, true))
    }

    // Rust decides which levels drop the laid-out text.
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (host != 0L) scheduleFrame(RustBridge.nativeTrimMemory(host, level))
    }

    override fun onPause() {
        // An open press would keep asking for frames.
        cancelTouch()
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
     * Offers a hardware key to the UI first, focused field or not. What the UI does not take goes
     * on to the platform.
     *
     * A key marked `FLAG_SOFT_KEYBOARD` was already offered by [RustInputConnection], so it goes
     * straight to the platform. A D-pad's centre shows the keyboard in a field, as in Android's
     * `TextView`.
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
        // Before super, which would save the autofill session of an activity that finishes.
        view?.hostAutofill?.end()
        flings.stopAll()
        finishDrawnReports()
        shutdownPlugins()
        if (host != 0L) {
            RustBridge.nativeDestroy(host)
            host = 0L
        }
        syncBack()
        super.onDestroy()
    }

    /** Runs on API 30 to 32 only. From API 33 the callback from [syncBack] gets the back. */
    @Suppress("OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        if (!sendBack(BACK_INVOKED, 0f, EDGE_NONE)) systemBack()
    }

    @Suppress("DEPRECATION")
    private fun systemBack() {
        super.onBackPressed()
    }

    /**
     * Returns whether the UI took it. The UI may start to move either way, so a frame is asked for.
     */
    private fun sendBack(kind: Int, fraction: Float, edge: Int): Boolean {
        if (host == 0L) return false
        val handled = RustBridge.nativeBack(host, kind, fraction, edge)
        scheduleFrame(true)
        return handled
    }

    /**
     * Registers the back callback only while the UI has a screen to pop. On the root screen a back
     * goes to the system, with its back-to-home animation.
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

    /** API 34 and later report the whole gesture, API 33 only the back itself. */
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
     * The UI may have lost its last screen to pop since the callback was registered. The back then
     * gets the system's default.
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
     * Also called when the window gets a new surface without `surfaceCreated`: the `Surface` object
     * stays the same over a new native window, and Rust moves to it.
     */
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        followSurface(holder, width, height)
    }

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
        finishDrawnReports()
    }

    /**
     * A view put into this window would never be drawn, since its surface is taken. A new instance
     * shows the message instead. Posted, since this runs inside a surface callback.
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
     * The window stays hidden, or at its old size, until [drawingFinished] runs. The report waits
     * until the renderer has presented this frame or a newer one, so the window never shows a
     * surface without it.
     *
     * Each report runs exactly once: with its frame, after [REPORT_TIMEOUT_MS], or as soon as there
     * is no surface or host. The main thread never waits for the render thread.
     */
    override fun surfaceRedrawNeededAsync(holder: SurfaceHolder, drawingFinished: Runnable) {
        // The window of a recreated activity may ask before any surfaceCreated.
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
        // All waiting reports take the newest frame, but keep the time limit of the oldest.
        reportFrame = RustBridge.nativeSubmittedFrames(host)
        if (reportDeadline == 0L) reportDeadline = SystemClock.uptimeMillis() + REPORT_TIMEOUT_MS
        checkDrawnReports()
    }

    /** The interface requires it. Android 8 and later call [surfaceRedrawNeededAsync] instead. */
    override fun surfaceRedrawNeeded(holder: SurfaceHolder) {
        handOver()
    }

    /**
     * Builds a frame now instead of at the next vsync. This runs inside the window's draw, so the
     * work that follows a frame (keyboard, clipboard, back) is left to the vsync frame it asks for.
     */
    private fun handOver() {
        if (host == 0L || !hasSurface) return
        RustBridge.nativeFrame(host, System.nanoTime())
        requestFrame()
    }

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
     * A move also sends the samples batched into it, oldest first and with their own times, so the
     * velocity counts every sample.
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
     * Hides other apps' overlay windows while this activity is in front, from Android 12 and only
     * when the app declares `HIDE_OVERLAY_WINDOWS`. `setHideOverlayWindows` throws without the
     * permission. Rust drops the touches that an overlay covers in any case.
     */
    private fun hideOverlayWindows() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        val granted = checkSelfPermission(Manifest.permission.HIDE_OVERLAY_WINDOWS) ==
            PackageManager.PERMISSION_GRANTED
        if (granted) window.setHideOverlayWindows(true)
    }

    /** Exact from API 34, in whole milliseconds before it. */
    private fun eventTimeNanos(event: MotionEvent): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            event.eventTimeNanos
        } else {
            event.eventTime * 1_000_000L
        }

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

    private fun syncPowerSaving() {
        if (host == 0L) return
        scheduleFrame(RustBridge.nativePowerSaving(host, PowerSaving.read(this)))
    }

    private fun syncReduceMotion() {
        if (host == 0L) return
        scheduleFrame(RustBridge.nativeReduceMotion(host, ReduceMotion.read(this)))
    }

    private fun applyConfig(config: Configuration) {
        val density = resources.displayMetrics.density
        // Before the host check, so that the first density is the one at the start.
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
        // A language change arrives here too. Rust reads the locale itself.
        val localeChanged = RustBridge.nativeLocale(host)
        val accentChanged = HostValues.syncAccent(host, this)
        scheduleFrame(configChanged || flingChanged || localeChanged || accentChanged)
        syncBarIcons()
    }

    /** Bold text on Android 12 and later, 0 when unset. */
    private fun fontWeightAdjustment(config: Configuration): Int {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return 0
        val adjustment = config.fontWeightAdjustment
        return if (adjustment == Configuration.FONT_WEIGHT_ADJUSTMENT_UNDEFINED) 0 else adjustment
    }

    /**
     * The bars have no background of their own, so their icons follow the page: light on a dark
     * page, dark on a light one. Before the first frame Rust answers with the system's setting.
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

    private fun timedFrame(frameTimeNanos: Long, presentNanos: Long, nextPresentNanos: Long) {
        if (host != 0L) {
            RustBridge.nativeVsyncTimes(host, frameTimeNanos, presentNanos, nextPresentNanos)
        }
        doFrame(frameTimeNanos)
    }

    /**
     * Called by Java's choreographer and, through `nativePostVsync`, by Rust. A vsync that already
     * had its frame draws nothing and asks for the next one.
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
     * Follows every native call: updates the back callback, posts the next frame or a delayed one
     * for the UI's next timer, answers the UI's requests and raises the accessibility events.
     *
     * Plugin work queued by a call into the app runs in frames. Without a surface or while stopped
     * none comes, so one plugin delivery is posted instead ([PluginDelivery]).
     */
    private fun scheduleFrame(wanted: Boolean) {
        syncBack()
        if (wanted) requestFrame() else requestDeadlineFrame()
        if (PluginDelivery.posts(hasSurface, started, quietDelivery)) pluginBridge?.deliverSoon()
        drainRequests()
        view?.flushAccessibility()
    }

    /** Carries out the requests that the UI and [HostAutofill]'s Rust half queued, oldest first. */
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
        // What starts another activity is dropped unless this one is started.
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
                // Confirmed only when the clipboard took it, since a cut removes the text then. A
                // refused copy (too large, or a secret below API 33) buzzes as a refused paste
                // does.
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

    private fun requestFrame() = frames.requestFrame(hasSurface)

    private fun requestDeadlineFrame() =
        frames.requestDeadlineFrame(host != 0L, hasSurface, deadlineDelayMs)

    /** Kept, since every frame and touch that wants no frame asks for it. */
    private val deadlineDelayMs: () -> Long? = {
        val deadline = RustBridge.nativeNextDeadlineNanos(host)
        if (deadline < 0) {
            null
        } else {
            // Rounded up to whole milliseconds. The cap keeps a deadline far away from overflowing
            // the delay: it wakes once a minute and asks again.
            val remaining = deadline - System.nanoTime()
            if (remaining <= 0) 0L else minOf(remaining / 1_000_000L + 1, MAX_DEADLINE_DELAY_MS)
        }
    }

    /** Rust's posted vsync callback cannot be removed. It arrives and does nothing. */
    private fun stopFrames() = frames.stop()

    /**
     * Android 16 lays every window out edge to edge, and Android 15 unless the theme opts out. This
     * does it for the others, so the view and the surface share one origin.
     */
    @Suppress("DEPRECATION")
    private fun edgeToEdge() {
        window.setDecorFitsSystemWindows(false)
    }

    /** Shows why the start failed. Only for a window whose surface was not taken. */
    private fun showMessage(text: Int) {
        val view = TextView(this)
        view.setText(text)
        view.setPadding(48, 48, 48, 48)
        // The message stays off the bars, which cover the window from Android 15 on.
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
         * Longer than a cold first frame or a swapchain rebuilt for a rotation takes, and short
         * enough that a renderer that hangs does not hold the window.
         */
        private const val REPORT_TIMEOUT_MS = 500L

        private const val STATE_GRAPHICS_FAILED = "framebind.host.graphicsFailed"

        // The codes and slots below cross JNI. Their Rust twins have the same names, in
        // `framebind-android`'s `host/mod.rs` and `ime/request.rs`. Tests on both sides compare
        // them with `src/test/resources/request-and-back-codes.txt`.

        /** The kinds of `nativeBack`. */
        internal const val BACK_STARTED = 0
        internal const val BACK_PROGRESS = 1
        internal const val BACK_CANCELLED = 2
        internal const val BACK_INVOKED = 3

        /** `BackEvent.EDGE_NONE`, which exists only from API 36. */
        internal const val EDGE_NONE = 2

        /** The kind, then four numbers. */
        internal const val REQUEST_ARRAY_LENGTH = 5

        /** The kinds of `nativeTakeRequest`, in slot 0 of its array. */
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

        internal const val REQUEST_OPEN_URL = 10
        internal const val REQUEST_SHARE_TEXT = 11
        internal const val REQUEST_HAPTIC = 12
        internal const val REQUEST_OPEN_APP_SETTINGS = 13

        internal const val REQUEST_AUTOFILL_ENTER = 14
        internal const val REQUEST_AUTOFILL_EXIT = 15
        internal const val REQUEST_AUTOFILL_CANCEL = 16

        /**
         * The slots of the request array, by kind. For start input, restart input and selection
         * changed: UTF-16 units, -1 and -1 without a composing range.
         */
        internal const val SLOT_SELECTION_START = 1
        internal const val SLOT_SELECTION_END = 2
        internal const val SLOT_COMPOSING_START = 3
        internal const val SLOT_COMPOSING_END = 4

        /** Copy. */
        internal const val SLOT_COPY_SENSITIVE = 1
        internal const val SLOT_COPY_SERIAL = 2

        /** Clear clipboard: the serial of the copy to clear. */
        internal const val SLOT_CLEAR_CLIPBOARD_SERIAL = 2

        /**
         * Fling start: the speed in px/s, and the time of the finger's `Up` in ns or 0. Fling stop
         * has the id alone.
         */
        internal const val SLOT_FLING_ID = 1
        internal const val SLOT_FLING_SPEED_PX = 2
        internal const val SLOT_FLING_AXIS = 3
        internal const val SLOT_FLING_UP_NS = 4

        /** Haptic: one of the `HAPTIC_*` below. */
        internal const val SLOT_HAPTIC_KIND = 1

        /** Autofill enter and exit. */
        internal const val SLOT_AUTOFILL_ID = 1

        /** One for each Rust `Haptic`, in its order. */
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
