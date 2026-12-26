package dev.framebind.nativetwin

// The gallery's theme tokens: the default look (Soft), copied from crates/framebind-widgets/src/
// soft.rs, with the spacing and radius steps of theme.rs. ThemeTest parses both files and fails
// when a value here differs. Plain Kotlin: no android.* imports, so the JVM tests can read it.
// The twin is frozen at its Home, List and Fields pages: it takes the tokens and draws its own
// shapes, so it does not draw Soft's hairline cards or its 12 dp buttons.

/** An ARGB colour int, as `android.graphics.Color.argb` makes it. */
fun argb(r: Int, g: Int, b: Int, a: Int = 255): Int = (a shl 24) or (r shl 16) or (g shl 8) or b

/** One colour per role of the gallery's `ColorRole`. */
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
    /** The filled button's container: `primary` is the accent as text, and darker in dark. */
    val primaryFill: Int,
    /** The line of a card and a divider. */
    val separator: Int,
)

/**
 * A text style: size in sp (dp in the gallery, equal at font scale 1.0), line height as a
 * multiple of it, and the font weight (kept as the framework has it; the twin draws one weight).
 */
data class TypeStyle(val size: Float, val lineHeight: Float, val weight: Int)

data class TypeScale(
    val title: TypeStyle,
    val headline: TypeStyle,
    val body: TypeStyle,
    val label: TypeStyle,
    val caption: TypeStyle,
)

/** Spacing steps in dp. */
data class Space(val xs: Float, val s: Float, val m: Float, val l: Float, val xl: Float)

/** Corner radii in dp. */
data class Radius(val s: Float, val m: Float, val l: Float, val full: Float)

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
    )

    /** Soft's `Touch` type scale: size, line height in dp over size, and weight. */
    val type = TypeScale(
        title = TypeStyle(20f, 26f / 20f, 600),
        headline = TypeStyle(16f, 22f / 16f, 600),
        body = TypeStyle(16f, 24f / 16f, 400),
        label = TypeStyle(15f, 20f / 15f, 500),
        caption = TypeStyle(13f, 18f / 13f, 400),
    )

    val space = Space(xs = 4f, s = 8f, m = 12f, l = 16f, xl = 24f)

    val radius = Radius(s = 8f, m = 12f, l = 16f, full = 999f)

    /** The smallest touch target, in dp (the gallery's `MIN_TOUCH_DP`). */
    const val MIN_TOUCH_DP = 48f

    fun colors(dark: Boolean): Colors = if (dark) this.dark else light
}
