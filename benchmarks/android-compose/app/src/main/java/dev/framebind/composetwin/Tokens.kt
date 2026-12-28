package dev.framebind.composetwin

fun argb(r: Int, g: Int, b: Int, a: Int = 255): Int = (a shl 24) or (r shl 16) or (g shl 8) or b

data class Colors(
    val background: Int,
    val surface: Int,
    val surfacePressed: Int,
    val onSurface: Int,
    val onSurfaceMuted: Int,
    val primary: Int,
    val onPrimary: Int,
    val primaryPressed: Int,
    val outline: Int,
    val danger: Int,
    val scrim: Int,
    val primaryFill: Int,
    val separator: Int,
    val tonalFill: Int,
    val sheet: Int,
    val overlayLine: Int,
    val overlayShadow: Int,
    val segmentTrack: Int,
    val segmentThumb: Int,
    val onSegmentTrack: Int,
    val fieldBorder: Int,
    val controlAccent: Int,
    val switchOn: Int,
    val switchOff: Int,
    val switchKnob: Int,
    val tileBlue: Int,
    val tileOrange: Int,
    val tilePurple: Int,
    val tileIndigo: Int,
    val tileGreen: Int,
    val onTile: Int,
    val accentTint: Int,
    val accentTintStrong: Int,
    val onSurfaceFaint: Int,
    val icon: Int,
    val chipOn: Int,
    val onChipOn: Int,
    val fillPressed: Int,
)

data class TypeStyle(val size: Float, val lineHeight: Float, val weight: Int)

data class TypeScale(
    val title: TypeStyle,
    val headline: TypeStyle,
    val body: TypeStyle,
    val label: TypeStyle,
    val caption: TypeStyle,
)

data class Space(val xs: Float, val s: Float, val m: Float, val l: Float, val xl: Float)

data class Radius(val s: Float, val m: Float, val l: Float, val xl: Float, val full: Float)

enum class ThemeMode {
    SYSTEM, LIGHT, DARK;

    fun isDark(systemDark: Boolean): Boolean = when (this) {
        SYSTEM -> systemDark
        LIGHT -> false
        DARK -> true
    }
}

object Tokens {
    val light = Colors(
        background = argb(250, 250, 250),
        surface = argb(255, 255, 255),
        surfacePressed = argb(244, 244, 245),
        onSurface = argb(24, 24, 27),
        onSurfaceMuted = argb(113, 113, 122),
        primary = argb(79, 70, 229),
        onPrimary = argb(255, 255, 255),
        primaryPressed = argb(55, 48, 163),
        outline = argb(212, 212, 216),
        danger = argb(220, 38, 38),
        scrim = argb(9, 9, 11, 102),
        primaryFill = argb(79, 70, 229),
        separator = argb(228, 228, 231),
        tonalFill = argb(255, 255, 255),
        sheet = argb(255, 255, 255),
        overlayLine = argb(228, 228, 231),
        overlayShadow = argb(0, 0, 0, 51),
        segmentTrack = argb(244, 244, 245),
        segmentThumb = argb(255, 255, 255),
        onSegmentTrack = argb(82, 82, 91),
        fieldBorder = argb(113, 113, 122),
        controlAccent = argb(79, 70, 229),
        switchOn = argb(79, 70, 229),
        switchOff = argb(113, 113, 122),
        switchKnob = argb(255, 255, 255),
        tileBlue = argb(244, 244, 245),
        tileOrange = argb(244, 244, 245),
        tilePurple = argb(244, 244, 245),
        tileIndigo = argb(244, 244, 245),
        tileGreen = argb(244, 244, 245),
        onTile = argb(63, 63, 70),
        accentTint = argb(79, 70, 229, 20),
        accentTintStrong = argb(79, 70, 229, 36),
        onSurfaceFaint = argb(161, 161, 170),
        icon = argb(63, 63, 70),
        chipOn = argb(24, 24, 27),
        onChipOn = argb(250, 250, 250),
        fillPressed = argb(228, 228, 231),
    )

    val dark = Colors(
        background = argb(9, 9, 11),
        surface = argb(24, 24, 27),
        surfacePressed = argb(39, 39, 42),
        onSurface = argb(250, 250, 250),
        onSurfaceMuted = argb(161, 161, 170),
        primary = argb(129, 140, 248),
        onPrimary = argb(255, 255, 255),
        primaryPressed = argb(67, 56, 202),
        outline = argb(63, 63, 70),
        danger = argb(248, 113, 113),
        scrim = argb(0, 0, 0, 153),
        primaryFill = argb(79, 70, 229),
        separator = argb(39, 39, 42),
        tonalFill = argb(39, 39, 42),
        sheet = argb(39, 39, 42),
        overlayLine = argb(63, 63, 70),
        overlayShadow = argb(0, 0, 0, 153),
        segmentTrack = argb(9, 9, 11),
        segmentThumb = argb(39, 39, 42),
        onSegmentTrack = argb(161, 161, 170),
        fieldBorder = argb(113, 113, 122),
        controlAccent = argb(99, 102, 241),
        switchOn = argb(99, 102, 241),
        switchOff = argb(113, 113, 122),
        switchKnob = argb(255, 255, 255),
        tileBlue = argb(39, 39, 42),
        tileOrange = argb(39, 39, 42),
        tilePurple = argb(39, 39, 42),
        tileIndigo = argb(39, 39, 42),
        tileGreen = argb(39, 39, 42),
        onTile = argb(212, 212, 216),
        accentTint = argb(129, 140, 248, 31),
        accentTintStrong = argb(129, 140, 248, 51),
        onSurfaceFaint = argb(113, 113, 122),
        icon = argb(212, 212, 216),
        chipOn = argb(250, 250, 250),
        onChipOn = argb(9, 9, 11),
        fillPressed = argb(63, 63, 70),
    )

    val type = TypeScale(
        title = TypeStyle(20f, 26f / 20f, 600),
        headline = TypeStyle(16f, 22f / 16f, 600),
        body = TypeStyle(16f, 24f / 16f, 400),
        label = TypeStyle(15f, 20f / 15f, 500),
        caption = TypeStyle(13f, 18f / 13f, 400),
    )

    val display = TypeStyle(28f, 34f / 28f, 600)

    val number = TypeStyle(32f, 36f / 32f, 600)

    val space = Space(xs = 4f, s = 8f, m = 12f, l = 16f, xl = 24f)

    val radius = Radius(s = 8f, m = 12f, l = 16f, xl = 20f, full = 999f)

    const val MIN_TOUCH_DP = 48f

    fun colors(dark: Boolean): Colors = if (dark) this.dark else light

    fun themeStatus(systemDark: Boolean, dark: Boolean): String {
        val system = if (systemDark) "dark" else "light"
        val shown = if (dark) "dark" else "light"
        return "system $system, showing $shown"
    }
}

/** Compose cannot draw the gallery's shadow, so this uses its own `shadow` modifier on purpose. */
object Overlay {
    const val SHADOW_DY_DP = 20f
    const val SHADOW_SIGMA_DP = 24f
    const val LINE_DP = 1f
    const val ELEVATION_DP = 24f
}
