package dev.framebind.composetwin

import androidx.compose.material3.LocalTonalElevationEnabled
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

/** The gallery's colour roles as Compose colours: what Material's scheme has no slot for. */
@Immutable
class AppColors(c: Colors) {
    val background = Color(c.background)
    val surface = Color(c.surface)
    val surfacePressed = Color(c.surfacePressed)
    val onSurface = Color(c.onSurface)
    val onSurfaceMuted = Color(c.onSurfaceMuted)
    val primary = Color(c.primary)
    val onPrimary = Color(c.onPrimary)
    val outline = Color(c.outline)
    val danger = Color(c.danger)
    val scrim = Color(c.scrim)
    val primaryFill = Color(c.primaryFill)
    val separator = Color(c.separator)
    val tonalFill = Color(c.tonalFill)
    val sheet = Color(c.sheet)
    val overlayLine = Color(c.overlayLine)
    val overlayShadow = Color(c.overlayShadow)
    val segmentTrack = Color(c.segmentTrack)
    val segmentThumb = Color(c.segmentThumb)
    val onSegmentTrack = Color(c.onSegmentTrack)
    val fieldBorder = Color(c.fieldBorder)
    val controlAccent = Color(c.controlAccent)
    val switchOn = Color(c.switchOn)
    val switchOff = Color(c.switchOff)
    val switchKnob = Color(c.switchKnob)
    val tileBlue = Color(c.tileBlue)
    val tileOrange = Color(c.tileOrange)
    val tilePurple = Color(c.tilePurple)
    val tileIndigo = Color(c.tileIndigo)
    val tileGreen = Color(c.tileGreen)
    val onTile = Color(c.onTile)
    val accentTint = Color(c.accentTint)
    val accentTintStrong = Color(c.accentTintStrong)
    val onSurfaceFaint = Color(c.onSurfaceFaint)
    val icon = Color(c.icon)
    val chipOn = Color(c.chipOn)
    val onChipOn = Color(c.onChipOn)
    val fillPressed = Color(c.fillPressed)
}

private val LightAppColors = AppColors(Tokens.light)
private val DarkAppColors = AppColors(Tokens.dark)

private val LocalAppColors = staticCompositionLocalOf { LightAppColors }

/** The theme's colours where a composable needs a role by name. */
object AppTheme {
    val colors: AppColors
        @Composable @ReadOnlyComposable get() = LocalAppColors.current
}

/** A role's style: size in sp, line height as the gallery's factor, its weight, no tracking. */
internal fun style(t: TypeStyle) = TextStyle(
    // The system default sans-serif, the family the gallery maps (the twin's Ui.style).
    fontFamily = FontFamily.Default,
    fontWeight = FontWeight(t.weight),
    fontSize = t.size.sp,
    lineHeight = t.lineHeight.em,
    letterSpacing = 0.sp,
)

/**
 * The gallery's type scale in Material's slots: Title as titleLarge, Headline as titleMedium,
 * Body as bodyLarge (Material's default for `Text`), Label as labelLarge (Material's buttons),
 * Caption as bodySmall.
 */
private val AppTypography = Typography(
    // Material's large top bar sets its expanded title in headlineMedium: Soft's Display.
    headlineMedium = style(Tokens.display),
    titleLarge = style(Tokens.type.title),
    titleMedium = style(Tokens.type.headline),
    bodyLarge = style(Tokens.type.body),
    labelLarge = style(Tokens.type.label),
    bodySmall = style(Tokens.type.caption),
)

private fun scheme(c: AppColors, dark: Boolean) = if (dark) {
    darkColorScheme(
        primary = c.primary, onPrimary = c.onPrimary, background = c.background,
        onBackground = c.onSurface, surface = c.surface, onSurface = c.onSurface,
        onSurfaceVariant = c.onSurfaceMuted, outline = c.outline, outlineVariant = c.outline,
        error = c.danger, surfaceTint = c.surface,
    )
} else {
    lightColorScheme(
        primary = c.primary, onPrimary = c.onPrimary, background = c.background,
        onBackground = c.onSurface, surface = c.surface, onSurface = c.onSurface,
        onSurfaceVariant = c.onSurfaceMuted, outline = c.outline, outlineVariant = c.outline,
        error = c.danger, surfaceTint = c.surface,
    )
}

private val LightScheme = scheme(LightAppColors, dark = false)
private val DarkScheme = scheme(DarkAppColors, dark = true)

/** Material 3 with the gallery's colours and type, light or dark. */
@Composable
fun ComposeTwinTheme(dark: Boolean, content: @Composable () -> Unit) {
    val colors = if (dark) DarkAppColors else LightAppColors
    MaterialTheme(
        colorScheme = if (dark) DarkScheme else LightScheme,
        typography = AppTypography,
    ) {
        // No tonal tint on raised surfaces: the gallery's cards are plain Surface colour.
        CompositionLocalProvider(
            LocalAppColors provides colors,
            LocalTonalElevationEnabled provides false,
            content = content,
        )
    }
}
