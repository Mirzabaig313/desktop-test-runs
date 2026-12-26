package dev.framebind.composetwin

import androidx.compose.animation.AnimatedContentScope
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.Color as ComposeColor

/**
 * One page of the page stack with what the gallery's navigator draws around it ([PushLook]): a
 * pushed page is painted on the theme background, and a page that can have another pushed over
 * it carries the black dim, whose cover is animated on the slide's own transition and spring.
 * The dim is read in the draw phase, so a frame of the push recomposes nothing for it.
 */
@Composable
fun AnimatedContentScope.PageLook(page: Screen, content: @Composable () -> Unit) {
    var look = Modifier.fillMaxSize()
    if (PushLook.paintsBackground(page)) look = look.background(AppTheme.colors.background)
    if (PushLook.canBeCovered(page)) {
        val cover = transition.animateFloat(
            transitionSpec = {
                spring(
                    dampingRatio = PushLook.SPRING_DAMPING_RATIO,
                    stiffness = PushLook.SPRING_STIFFNESS,
                    visibilityThreshold = PushLook.COVER_THRESHOLD,
                )
            },
            label = "cover",
        ) { state -> PushLook.coverOf(state == EnterExitState.Visible) }
        look = look.drawWithContent {
            drawContent()
            drawDim(PushLook.dimAlpha(cover.value))
        }
    }
    Box(look) { content() }
}

private fun DrawScope.drawDim(alpha: Float) {
    if (alpha > 0f) drawRect(ComposeColor.Black.copy(alpha = alpha))
}
