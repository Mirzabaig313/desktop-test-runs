package dev.framebind.composetwin

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.SpringSpec
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * Drives the island dialog's animations from an [IslandSequence]: the sequence decides the phase,
 * this class runs the spring and the content fade that the phase asks for and reports back what
 * they did. What the draw phase and the layer blocks read is snapshot state, so a frame of the
 * motion redraws and recomposes nothing.
 */
internal class IslandMotion {
    private val sequence = IslandSequence()

    // A lower bound of 0 ends the exit's animation the moment the progress reaches the pill.
    val progress = Animatable(0f).apply { updateBounds(lowerBound = 0f) }
    val content = Animatable(0f)
    var visible by mutableStateOf(false)
        private set
    var settled by mutableStateOf(false)
        private set
    var actionsEnabled by mutableStateOf(false)
        private set
    var shieldUp by mutableStateOf(true)
        private set
    var pill by mutableStateOf<DpRect?>(null)
    var card by mutableStateOf<DpRect?>(null)

    /** Whether "Close" runs when clicked: enabled, and the dialog is not leaving. */
    val acceptsClicks: Boolean get() = sequence.actionsAcceptClicks

    private fun sync() {
        visible = sequence.visible
        settled = sequence.settled
        actionsEnabled = sequence.actionsEnabled
        shieldUp = sequence.shieldUp
    }

    /** Opens or closes, then runs the phases until the dialog rests or is gone. */
    suspend fun run(open: Boolean, density: Float) {
        if (open) sequence.open() else sequence.close(content.value)
        sync()
        while (true) {
            when (sequence.phase) {
                IslandPhase.GONE, IslandPhase.SETTLED -> return
                IslandPhase.ENTERING -> enter(density)
                IslandPhase.CLOSING_FADE -> fadeOut(density)
                IslandPhase.SHRINKING -> shrink(density)
            }
        }
    }

    private fun springFor(density: Float): SpringSpec<Float>? {
        val travel = IslandModel.maxTravelDp(pill ?: return null, card ?: return null)
        return spring(
            dampingRatio = IslandModel.DAMPING_RATIO,
            stiffness = IslandModel.STIFFNESS,
            visibilityThreshold = IslandModel.visibilityThreshold(travel, density),
        )
    }

    private suspend fun enter(density: Float) {
        val pillRect = snapshotFlow { pill }.filterNotNull().first()
        val cardRect = snapshotFlow { card }.filterNotNull().first()
        val spec = checkNotNull(springFor(density)) { "pill and card are measured" }
        coroutineScope {
            launch {
                if (!sequence.actionsEnabled) {
                    snapshotFlow { startsContent(pillRect, cardRect) }.first { it }
                    sequence.onContentShowing()
                    sync()
                }
                fadeIn()
                sequence.onContentFullyIn()
                sync()
            }
            progress.animateTo(1f, spec)
            sequence.onSpringSettled()
            sync()
        }
    }

    private fun startsContent(pill: DpRect, card: DpRect): Boolean {
        val p = progress.value
        val shape = IslandModel.shapeRect(p, pill, card)
        return IslandModel.contentStarts(shape, card, IslandModel.shapeRadius(p, shape))
    }

    /** The fade-in curve from the content's own level, so a turned fade does not jump. */
    private suspend fun fadeIn() {
        val start = IslandModel.fadeInStart(content.value)
        val ms = IslandModel.fadeDurationMs(IslandModel.CONTENT_IN_MS, start).toInt()
        if (ms <= 0) {
            content.snapTo(1f)
            return
        }
        content.animateTo(1f, tween(ms, easing = Easing { IslandModel.fadeInEasing(start, it) }))
    }

    /** The close: the content fades out while the spring is held at 1, then the target is 0. */
    private suspend fun fadeOut(density: Float) {
        val spec = springFor(density)
        coroutineScope {
            val hold = launch { if (spec != null) progress.animateTo(1f, spec) }
            val start = IslandModel.fadeOutStart(content.value)
            val ms = IslandModel.fadeDurationMs(IslandModel.CONTENT_OUT_MS, start).toInt()
            if (ms <= 0) {
                content.snapTo(0f)
            } else {
                val easing = Easing { IslandModel.fadeOutEasing(start, it) }
                content.animateTo(0f, tween(ms, easing = easing))
            }
            hold.cancel()
        }
        sequence.onContentFadedOut()
        sync()
    }

    private suspend fun shrink(density: Float) {
        springFor(density)?.let { progress.animateTo(0f, it) }
        sequence.onShapeAtPill()
        sync()
    }
}
