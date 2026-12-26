package dev.framebind.nativetwin

import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.Message
import android.view.FrameMetrics
import android.view.View
import android.view.ViewTreeObserver
import android.view.Window
import android.widget.TextView

/**
 * The footer line below every page, as the gallery's (crates/framebind-gallery/src/lib.rs
 * `footer`): muted Caption, one line, hidden from accessibility, "ui -- ms · gpu -- ms" until
 * the first frame, then the last frame's UI-thread time and render-thread time, at most once a
 * second while frames are drawn.
 *
 * Fed by `Window.addOnFrameMetricsAvailableListener` on a thread of its own. Per frame it only
 * checks the once-a-second gate; when due it reads that frame's metrics (the last frame,
 * sampled once a second, as the gallery shows its last frame) and sends the two numbers to the
 * main thread in a pooled `Message`. The text is set in the next frame's
 * pre-draw pass, so, as in the gallery, a new line rides on a frame that is drawn anyway and
 * never causes one (no frame at rest). One string a second; nothing allocated per frame.
 *
 * UI time: input, animation, layout and measure, draw and sync (the UI thread's part of a HWUI
 * frame). Render time: command issue and swap buffers (the render thread's record and submit,
 * the gallery's "gpu" number).
 */
class Footer(private val window: Window, ui: Ui) :
    Window.OnFrameMetricsAvailableListener, Handler.Callback, ViewTreeObserver.OnPreDrawListener {

    val view: TextView = ui.text(
        FooterText.PLACEHOLDER,
        TypeRole.CAPTION,
        ColorRole.ON_SURFACE_MUTED,
        oneLine = true,
    )

    private val thread = HandlerThread("FrameMetrics")
    private val main = Handler(Looper.getMainLooper(), this)
    private val gate = FooterGate()

    // Main thread only.
    private var pending = false
    private var uiUs = 0
    private var gpuUs = 0

    init {
        view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        view.setPadding(
            ui.dp(Tokens.space.l),
            ui.dp(Tokens.space.xs),
            ui.dp(Tokens.space.l),
            ui.dp(Tokens.space.s),
        )
    }

    fun start() {
        thread.start()
        window.addOnFrameMetricsAvailableListener(this, Handler(thread.looper))
        view.viewTreeObserver.addOnPreDrawListener(this)
    }

    fun stop() {
        window.removeOnFrameMetricsAvailableListener(this)
        view.viewTreeObserver.removeOnPreDrawListener(this)
        thread.quitSafely()
        main.removeMessages(STATS)
    }

    // The metrics thread.
    override fun onFrameMetricsAvailable(window: Window, metrics: FrameMetrics, dropCount: Int) {
        if (!gate.due(System.nanoTime())) return
        val ui = metrics.getMetric(FrameMetrics.INPUT_HANDLING_DURATION) +
            metrics.getMetric(FrameMetrics.ANIMATION_DURATION) +
            metrics.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION) +
            metrics.getMetric(FrameMetrics.DRAW_DURATION) +
            metrics.getMetric(FrameMetrics.SYNC_DURATION)
        val render = metrics.getMetric(FrameMetrics.COMMAND_ISSUE_DURATION) +
            metrics.getMetric(FrameMetrics.SWAP_BUFFERS_DURATION)
        main.obtainMessage(STATS, (ui / 1_000).toInt(), (render / 1_000).toInt()).sendToTarget()
    }

    // The main thread.
    override fun handleMessage(msg: Message): Boolean {
        uiUs = msg.arg1
        gpuUs = msg.arg2
        pending = true
        return true
    }

    override fun onPreDraw(): Boolean {
        if (pending) {
            pending = false
            view.text = FooterText.format(uiUs, gpuUs)
        }
        return true
    }

    private companion object {
        const val STATS = 1
    }
}
