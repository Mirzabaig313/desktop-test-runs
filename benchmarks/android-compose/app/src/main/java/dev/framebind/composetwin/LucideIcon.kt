package dev.framebind.composetwin

import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * A Lucide icon as a Compose `ImageVector`: its paths stroked 2 units wide with round caps and
 * joins on a 24 unit view box, as the gallery draws them. The stroke is black and the `Icon`'s
 * tint recolours it, so one vector serves every colour.
 */
private fun IconPaths.toImageVector(): ImageVector {
    val builder = ImageVector.Builder(
        name = name,
        defaultWidth = Lucide.VIEWBOX.dp,
        defaultHeight = Lucide.VIEWBOX.dp,
        viewportWidth = Lucide.VIEWBOX,
        viewportHeight = Lucide.VIEWBOX,
    )
    for (path in paths) {
        builder.addPath(
            pathData = PathParser().parsePathString(path).toNodes(),
            stroke = SolidColor(Color.Black),
            strokeLineWidth = Lucide.STROKE_WIDTH,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        )
    }
    return builder.build()
}

/**
 * [icon] at [size] in [tint]. With a [description] it is an image to accessibility services;
 * without one it is decoration, as the gallery's icons inside a named control.
 */
@Composable
fun LucideIcon(icon: IconPaths, size: Dp, tint: Color, description: String? = null) {
    val vector = remember(icon) { icon.toImageVector() }
    Icon(vector, contentDescription = description, modifier = Modifier.size(size), tint = tint)
}
