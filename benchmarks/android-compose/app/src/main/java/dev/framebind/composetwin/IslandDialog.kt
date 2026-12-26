package dev.framebind.composetwin

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp

/**
 * The island dialog in the app's own window (the gallery's `DialogMotion::Island`, design
 * 2026-12-03-island-dialog): the card grows out of a pill at the top centre of the
 * safe area on the gallery's default spring (stiffness 60, damping ratio 0.7), drawn by
 * `drawBehind` over a scrim with the card's shadow cast by a layer of the same outline, its
 * content fading in once the shape covers it. Nothing on the card moves or scales. At rest the
 * card and the scrim draw themselves, as the platform dialog's do. [open] opens and closes it; a
 * close during the motion turns it round from where it is. A tap on the scrim and Back call
 * [onDismiss].
 */
@Composable
fun BoxScope.IslandDialog(open: Boolean, onDismiss: () -> Unit) {
    val motion = remember { IslandMotion() }
    val density = LocalDensity.current
    LaunchedEffect(open) { motion.run(open, density.density) }
    BackHandler(enabled = open, onBack = onDismiss)
    if (!motion.visible) return
    val c = AppTheme.colors
    val pill = pillRect(density)
    SideEffect { motion.pill = pill }
    Box(
        Modifier
            .fillMaxSize()
            .drawBehind { drawIsland(motion, c.scrim, c.sheet, density.density) }
            .then(if (motion.settled) Modifier.background(c.scrim) else Modifier)
            .pointerInput(Unit) { detectTapGestures { onDismiss() } },
    ) {
        if (!motion.settled) IslandShadow(motion, c.overlayShadow)
        Box(
            Modifier.fillMaxSize().safeDrawingPadding().padding(Tokens.space.l.dp),
            contentAlignment = Alignment.Center,
        ) {
            DialogCard(
                onClose = { if (motion.acceptsClicks) onDismiss() },
                modifier = Modifier
                    .onGloballyPositioned { motion.card = it.toDpRect(density.density) }
                    .then(if (motion.shieldUp) Modifier.takeTouches() else Modifier),
                closeEnabled = motion.actionsEnabled,
                settled = motion.settled,
                contentAlpha = { motion.content.value },
            )
        }
    }
}

/** The pill for this window: centred on the safe area's line, below its top. */
@Composable
private fun pillRect(density: Density): DpRect {
    val d = density.density
    val windowWidthDp = LocalWindowInfo.current.containerSize.width / d
    val safe = WindowInsets.systemBars.union(WindowInsets.displayCutout)
    return IslandModel.pillRect(
        windowWidthDp = windowWidthDp,
        safeStartDp = safe.getLeft(density, LayoutDirection.Ltr) / d,
        safeEndDp = safe.getRight(density, LayoutDirection.Ltr) / d,
        safeTopDp = safe.getTop(density) / d,
        cardWidthDp = minOf(SheetsModel.DIALOG_MAX_WIDTH_DP, windowWidthDp - 2 * Tokens.space.l),
    )
}

/**
 * Takes every pointer event on the card before its parts see them, as the gallery's shield does
 * before the content shows and while the dialog leaves.
 */
private fun Modifier.takeTouches(): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            event.changes.forEach { it.consume() }
        }
    }
}

private fun LayoutCoordinates.toDpRect(density: Float): DpRect {
    val r = boundsInRoot()
    return DpRect(r.left / density, r.top / density, r.right / density, r.bottom / density)
}

/** The scrim and the shape of this frame; nothing once the card and scrim draw themselves. */
private fun DrawScope.drawIsland(motion: IslandMotion, scrim: Color, surface: Color, d: Float) {
    if (motion.settled) return
    val pill = motion.pill ?: return
    val card = motion.card ?: return
    val p = motion.progress.value
    drawRect(scrim.copy(alpha = scrim.alpha * IslandModel.scrimAlpha(p)))
    val shape = IslandModel.shapeRect(p, pill, card)
    drawRoundRect(
        color = surface.copy(alpha = surface.alpha * IslandModel.shapeAlpha(p)),
        topLeft = Offset(shape.left * d, shape.top * d),
        size = Size(shape.width * d, shape.height * d),
        cornerRadius = CornerRadius(IslandModel.shapeRadius(p, shape) * d),
    )
}

/** An outline of this frame's shape, so a layer's shadow follows the moving rounded rect. */
private data class IslandShape(val rect: DpRect, val radiusDp: Float) : Shape {
    override fun createOutline(
        size: Size,
        layoutDirection: LayoutDirection,
        density: Density,
    ): Outline {
        val d = density.density
        return Outline.Rounded(
            RoundRect(
                rect.left * d,
                rect.top * d,
                rect.right * d,
                rect.bottom * d,
                CornerRadius(radiusDp * d),
            ),
        )
    }
}

/**
 * The card's shadow while the shape moves: an empty layer over the window whose outline is the
 * shape of this frame and whose elevation is the settled card's, so nothing pops at the settle.
 * The layer block reads the progress, so a frame updates the outline and recomposes nothing.
 */
@Composable
private fun IslandShadow(motion: IslandMotion, shadowColor: Color) {
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            val pill = motion.pill
            val card = motion.card
            if (pill == null || card == null) {
                alpha = 0f
                return@graphicsLayer
            }
            val p = motion.progress.value
            val shape = IslandModel.shapeRect(p, pill, card)
            alpha = IslandModel.shapeAlpha(p)
            shadowElevation = Overlay.ELEVATION_DP.dp.toPx()
            ambientShadowColor = shadowColor
            spotShadowColor = shadowColor
            this.shape = IslandShape(shape, IslandModel.shapeRadius(p, shape))
            clip = false
        },
    )
}
