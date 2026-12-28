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

private fun uiMicros(m: FrameMetrics): Int = ((
    m.getMetric(FrameMetrics.INPUT_HANDLING_DURATION) +
        m.getMetric(FrameMetrics.ANIMATION_DURATION) +
        m.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION) +
        m.getMetric(FrameMetrics.DRAW_DURATION) +
        m.getMetric(FrameMetrics.SYNC_DURATION)
    ) / 1_000).toInt()

private fun renderMicros(m: FrameMetrics): Int = ((
    m.getMetric(FrameMetrics.COMMAND_ISSUE_DURATION) +
        m.getMetric(FrameMetrics.SWAP_BUFFERS_DURATION)
    ) / 1_000).toInt()

private fun gpuMicros(m: FrameMetrics): Int =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        FooterText.gpuMicros(m.getMetric(FrameMetrics.GPU_DURATION))
    } else {
        FooterText.UNKNOWN
    }
