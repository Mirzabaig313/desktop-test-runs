package dev.framebind.composetwin

import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.view.FrameMetrics
import android.view.Window
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/**
 * The footer line below every page, as the gallery's (crates/framebind-gallery/src/lib.rs
 * `footer`) and the twin's Footer.kt: muted Caption, one line, hidden from accessibility,
 * "ui -- ms · render -- ms · gpu -- ms" until the first frame, then the last frame's UI-thread
 * time, render-thread time and GPU time, at most once a second while frames are drawn.
 *
 * Fed by `Window.addOnFrameMetricsAvailableListener` on a thread of its own, with the twin's
 * sums. Per frame it only checks the once-a-second gate; when due it posts the new line to the
 * main thread, which writes it to a state. Unlike the twin, that write asks Compose for a frame
 * of its own: during motion it rides a frame drawn anyway, and after the last frame of a motion
 * it can draw one more frame (README, parity table). No frame comes without one before it, so
 * nothing is drawn at rest.
 */
@Composable
fun FooterLine(window: Window) {
    var line by remember { mutableStateOf(FooterText.PLACEHOLDER) }
    DisposableEffect(window) {
        val thread = HandlerThread("FrameMetrics").apply { start() }
        val main = Handler(Looper.getMainLooper())
        val gate = FooterGate()
        val listener = Window.OnFrameMetricsAvailableListener { _, metrics, _ ->
            if (gate.due(System.nanoTime())) {
                val text = FooterText.format(
                    uiMicros(metrics),
                    renderMicros(metrics),
                    gpuMicros(metrics),
                )
                main.post { line = text }
            }
        }
        window.addOnFrameMetricsAvailableListener(listener, Handler(thread.looper))
        onDispose {
            window.removeOnFrameMetricsAvailableListener(listener)
            thread.quitSafely()
            main.removeCallbacksAndMessages(null)
        }
    }
    Text(
        line,
        modifier = Modifier
            .fillMaxWidth()
            .padding(
                start = Tokens.space.l.dp,
                top = Tokens.space.xs.dp,
                end = Tokens.space.l.dp,
                bottom = Tokens.space.s.dp,
            )
            .clearAndSetSemantics {},
        style = MaterialTheme.typography.bodySmall,
        color = AppTheme.colors.onSurfaceMuted,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/** Input, animation, layout and measure, draw and sync: the UI thread's part of a frame. */
private fun uiMicros(m: FrameMetrics): Int = ((
    m.getMetric(FrameMetrics.INPUT_HANDLING_DURATION) +
        m.getMetric(FrameMetrics.ANIMATION_DURATION) +
        m.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION) +
        m.getMetric(FrameMetrics.DRAW_DURATION) +
        m.getMetric(FrameMetrics.SYNC_DURATION)
    ) / 1_000).toInt()

/** Command issue and swap buffers: the render thread's record and submit. */
private fun renderMicros(m: FrameMetrics): Int = ((
    m.getMetric(FrameMetrics.COMMAND_ISSUE_DURATION) +
        m.getMetric(FrameMetrics.SWAP_BUFFERS_DURATION)
    ) / 1_000).toInt()

/**
 * The GPU's time for the frame, `FrameMetrics.GPU_DURATION` (API 31 and later; unknown before).
 * What a device puts in it is not confirmed on the phone.
 */
private fun gpuMicros(m: FrameMetrics): Int =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        FooterText.gpuMicros(m.getMetric(FrameMetrics.GPU_DURATION))
    } else {
        FooterText.UNKNOWN
    }
