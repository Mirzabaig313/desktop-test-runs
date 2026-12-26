package dev.framebind.composetwin

// The gallery's theme tokens: the default look (Soft), copied from crates/framebind-widgets/src/
// soft.rs, with the spacing and radius steps of theme.rs (the platform-views twin's Theme.kt holds
// the same values). ThemeTest parses both files and fails when a value here differs. Plain Kotlin:
// no android.* or Compose imports, so the JVM tests can read it.

/** An ARGB colour int. */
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
    /** The tonal button's container: `surface` in light, the quiet fill in dark (`Controls::tonal_fill`). */
    val tonalFill: Int,
    /** A dialog's and a sheet's fill, the sheet material: `surface` in light, the quiet fill (zinc 800) in dark. */
    val sheet: Int,
    /** The overlay level's 1 dp line (E3): `separator` in light, `outline` in dark. */
    val overlayLine: Int,
    /** The overlay level's shadow colour (E3): black at alpha 51 in light, 153 in dark. */
    val overlayShadow: Int,
    /** The sunken track of the segmented control (`ColorRole::SegmentTrack`). */
    val segmentTrack: Int,
    /** The thumb under the chosen segment (`ColorRole::SegmentThumb`). */
    val segmentThumb: Int,
    /** The label of an unchosen segment (`ColorRole::OnSegmentTrack`). */
    val onSegmentTrack: Int,
    /** A text field's 1 dp border (`field_border`, zinc 500 for 3:1). */
    val fieldBorder: Int,
    /** A checked box, a chosen radio and a slider (`ColorRole::ControlAccent`). */
    val controlAccent: Int,
    /** The accent on a switched-on track. */
    val switchOn: Int,
    /** The off track (zinc 500 in both themes). */
    val switchOff: Int,
    /** The switch knob. */
    val switchKnob: Int,
    /** The five icon tile fills of Soft: all the quiet fill, five roles for the looks that tint them. */
    val tileBlue: Int,
    val tileOrange: Int,
    val tilePurple: Int,
    val tileIndigo: Int,
    val tileGreen: Int,
    /** The symbol on a tile. */
    val onTile: Int,
    /** A selected row and the selected tab's fill: the accent at a low alpha. */
    val accentTint: Int,
    /** A selected row while pressed. */
    val accentTintStrong: Int,
    /** Placeholder, chevron and disabled text. */
    val onSurfaceFaint: Int,
    /** A plain icon. */
    val icon: Int,
    /** A chosen chip's fill, and the label on it. */
    val chipOn: Int,
    val onChipOn: Int,
    /** A pressed row's and chip's fill. */
    val fillPressed: Int,
)

/**
 * A text style: size in sp (dp in the gallery, equal at font scale 1.0), line height factor, and
 * the font weight.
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

/**
 * Corner radii in dp. [xl] is the overlay level's radius (soft.rs `levels`, a dialog's corners),
 * which `RADIUS` in theme.rs has no step for.
 */
data class Radius(val s: Float, val m: Float, val l: Float, val xl: Float, val full: Float)

/** The theme the app shows: the system's, or one chosen on Home (the gallery's `ThemeMode`). */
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

    /** Soft's `Touch` type scale: size, line height in dp over size, and weight. */
    val type = TypeScale(
        title = TypeStyle(20f, 26f / 20f, 600),
        headline = TypeStyle(16f, 22f / 16f, 600),
        body = TypeStyle(16f, 24f / 16f, 400),
        label = TypeStyle(15f, 20f / 15f, 500),
        caption = TypeStyle(13f, 18f / 13f, 400),
    )

    /** A page's large title (soft.rs `DISPLAY_TOUCH`, 28 / 34 at 600). */
    val display = TypeStyle(28f, 34f / 28f, 600)

    /** A large figure (`NUMBER_TOUCH`, 32 / 36 at 600). */
    val number = TypeStyle(32f, 36f / 32f, 600)

    val space = Space(xs = 4f, s = 8f, m = 12f, l = 16f, xl = 24f)

    val radius = Radius(s = 8f, m = 12f, l = 16f, xl = 20f, full = 999f)

    /** The smallest touch target, in dp (the gallery's `MIN_TOUCH_DP`). */
    const val MIN_TOUCH_DP = 48f

    fun colors(dark: Boolean): Colors = if (dark) this.dark else light

    /** The Theme card's status line (home.rs). */
    fun themeStatus(systemDark: Boolean, dark: Boolean): String {
        val system = if (systemDark) "dark" else "light"
        val shown = if (dark) "dark" else "light"
        return "system $system, showing $shown"
    }
}

/**
 * The overlay level (E3, a dialog): soft.rs `levels` draws it with a 1 dp line and one Gaussian
 * shadow, [SHADOW_DY_DP] down with a sigma of [SHADOW_SIGMA_DP]. Compose has no such shadow, so
 * the twin draws the idiomatic one, `Modifier.shadow` at [ELEVATION_DP] with the colours of
 * [Colors.overlayShadow] (the platform's own shadow, a different picture of the same depth).
 * [ELEVATION_DP] is 24 dp, the Material elevation of a dialog and the top step of its scale: the
 * one a Compose developer reaches for to float a card over a scrim, and the nearest to a shadow
 * 20 dp down. The shadow's picture on the phone is not matched pixel for pixel to Soft's.
 */
object Overlay {
    const val SHADOW_DY_DP = 20f
    const val SHADOW_SIGMA_DP = 24f
    const val LINE_DP = 1f
    const val ELEVATION_DP = 24f
}
