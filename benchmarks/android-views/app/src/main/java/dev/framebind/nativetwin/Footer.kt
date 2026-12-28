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

/** The gallery's footer line. */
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
