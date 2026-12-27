package dev.framebind.composetwin

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The tokens against the framework's own (soft.rs for the colours and the type scale, theme.rs
 * for the spacing and the radii), so a token change there fails here.
 */
class ThemeTest {
    private val theme: String by lazy { read("crates/framebind-widgets/src/theme.rs") }
    private val soft: String by lazy { read("crates/framebind-widgets/src/soft.rs") }

    /** [path] (relative to the repository's root), found by walking up from the test's working folder. */
    private fun read(path: String): String {
        var dir: File? = File("").absoluteFile
        while (dir != null) {
            val f = File(dir, path)
            if (f.isFile) return f.readText()
            dir = dir.parentFile
        }
        error("$path not found above the test's working directory")
    }

    /** The body of `const|pub const NAME: Type = Type { ... };` in [source]. */
    private fun block(source: String, name: String): String {
        val start = Regex("""const $name: \w+ = \w+ \{""").find(source)
            ?: error("no const $name")
        val end = source.indexOf("\n};", start.range.last)
        return source.substring(start.range.last + 1, end)
    }

    /** soft.rs's named colours: `const ZINC_50: Rgba = Rgba(250, 250, 250, 255);`. */
    private val named: Map<String, Int> by lazy {
        Regex("""const (\w+): Rgba = Rgba\((\d+), (\d+), (\d+), (\d+)\);""")
            .findAll(soft)
            .associate {
                val (name, r, g, b, a) = it.destructured
                name to argb(r.toInt(), g.toInt(), b.toInt(), a.toInt())
            }
    }

    /** The colours of soft.rs's `LIGHT` or `DARK`, by field: a named constant or a literal. */
    private fun colors(name: String): Map<String, Int> =
        Regex("""(\w+): (?:([A-Z][A-Z0-9_]*)|Rgba\((\d+), (\d+), (\d+), (\d+)\)),""")
            .findAll(block(soft, name))
            .associate {
                val (field, constant, r, g, b, a) = it.destructured
                field to if (constant.isNotEmpty()) {
                    named[constant] ?: error("no colour $constant")
                } else {
                    argb(r.toInt(), g.toInt(), b.toInt(), a.toInt())
                }
            }

    private fun numbers(name: String): Map<String, Float> =
        Regex("""(\w+): ([\d.]+),""").findAll(block(theme, name)).associate {
            it.groupValues[1] to it.groupValues[2].toFloat()
        }

    private fun ours(c: Colors) = mapOf(
        "background" to c.background,
        "surface" to c.surface,
        "surface_pressed" to c.surfacePressed,
        "on_surface" to c.onSurface,
        "on_surface_muted" to c.onSurfaceMuted,
        "primary" to c.primary,
        "on_primary" to c.onPrimary,
        "primary_pressed" to c.primaryPressed,
        "outline" to c.outline,
        "danger" to c.danger,
        "scrim" to c.scrim,
        "primary_fill" to c.primaryFill,
        "separator" to c.separator,
        "segment_track" to c.segmentTrack,
        "segment_thumb" to c.segmentThumb,
        "on_segment_track" to c.onSegmentTrack,
        // The roles of the redesign's controls.
        "field_border" to c.fieldBorder,
        "control_accent" to c.controlAccent,
        "switch_on" to c.switchOn,
        "switch_off" to c.switchOff,
        "switch_knob" to c.switchKnob,
        "tile_blue" to c.tileBlue,
        "tile_orange" to c.tileOrange,
        "tile_purple" to c.tilePurple,
        "tile_indigo" to c.tileIndigo,
        "tile_green" to c.tileGreen,
        "on_tile" to c.onTile,
        "accent_tint" to c.accentTint,
        "accent_tint_strong" to c.accentTintStrong,
        "on_surface_faint" to c.onSurfaceFaint,
        "icon" to c.icon,
        "chip_on" to c.chipOn,
        "on_chip_on" to c.onChipOn,
        "fill_pressed" to c.fillPressed,
    )

    /** What the twin copies of a theme's [colors]: the roles it uses, no others. */
    private fun copied(name: String): Map<String, Int> {
        val all = colors(name)
        return ours(Tokens.light).keys.associateWith { all[it] ?: error("no field $it in $name") }
    }

    @Test
    fun colors_match_soft_rs() {
        assertEquals(copied("LIGHT"), ours(Tokens.light))
        assertEquals(copied("DARK"), ours(Tokens.dark))
    }

    @Test
    fun the_tonal_fill_is_surface_in_light_and_the_quiet_fill_in_dark() {
        // `soft_theme` sets `Controls::tonal_fill` to `Surface` in light and `Fill` in dark; the
        // twin's `surfacePressed` is the framework's `surface_pressed`, which equals `fill`.
        assertEquals(Tokens.light.surface, Tokens.light.tonalFill)
        assertEquals(Tokens.dark.surfacePressed, Tokens.dark.tonalFill)
        assertEquals(colors("LIGHT")["fill"], Tokens.light.surfacePressed)
        assertEquals(colors("DARK")["fill"], Tokens.dark.surfacePressed)
    }

    @Test
    fun type_space_and_radius_match_the_framework() {
        // soft.rs's `TYPE_TOUCH`: five `style(size, line dp, weight)` calls, title first.
        val start = soft.indexOf("const TYPE_TOUCH: TypeScale")
        assertTrue("TYPE_TOUCH in soft.rs", start >= 0)
        val scale = Regex("""style\(([\d.]+), ([\d.]+), (\d+)\)""")
            .findAll(soft.substring(start, soft.indexOf(");", start)))
            .map {
                val (size, line, weight) = it.destructured
                Triple(size.toFloat(), line.toFloat() / size.toFloat(), weight.toInt())
            }
            .toList()
        assertEquals(5, scale.size)
        val t = Tokens.type
        val ourType = listOf(t.title, t.headline, t.body, t.label, t.caption)
            .map { Triple(it.size, it.lineHeight, it.weight) }
        assertEquals(scale, ourType)
        val s = Tokens.space
        assertEquals(
            numbers("SPACE"),
            mapOf("xs" to s.xs, "s" to s.s, "m" to s.m, "l" to s.l, "xl" to s.xl),
        )
        val r = Tokens.radius
        assertEquals(numbers("RADIUS"), mapOf("s" to r.s, "m" to r.m, "l" to r.l, "full" to r.full))
    }

    @Test
    fun display_and_number_types_match_soft_rs() {
        // `const DISPLAY_TOUCH: TypeStyle = style(28.0, 34.0, 600);`, and the same for NUMBER.
        fun touch(name: String, ours: TypeStyle) {
            val m = Regex("""const $name: TypeStyle = style\(([\d.]+), ([\d.]+), (\d+)\);""")
                .find(soft) ?: error("no const $name")
            val (size, line, weight) = m.destructured
            assertEquals(
                Triple(size.toFloat(), line.toFloat() / size.toFloat(), weight.toInt()),
                Triple(ours.size, ours.lineHeight, ours.weight),
            )
        }
        touch("DISPLAY_TOUCH", Tokens.display)
        touch("NUMBER_TOUCH", Tokens.number)
    }

    @Test
    fun overlay_level_matches_soft_rs() {
        // soft.rs's `levels`: the dialog's radius is the third of the touch sizes, and its shadow
        // is `shadow_of(dy, sigma, dark, light alpha, dark alpha)`.
        val levels = soft.substring(soft.indexOf("const fn levels("))
        val sizes = Regex("""\} else \{\s*\(([\d.]+), ([\d.]+), ([\d.]+)\)""").find(levels)
            ?: error("no touch sizes in levels")
        assertEquals(sizes.groupValues[3].toFloat(), Tokens.radius.xl, 0f)
        val dialog = levels.substring(levels.indexOf("Level::new(dialog)"))
        val shadow = Regex("""shadow_of\(([\d.]+), ([\d.]+), dark, (\d+), (\d+)\)""").find(dialog)
            ?: error("no shadow on the dialog")
        val (dy, sigma, lightAlpha, darkAlpha) = shadow.destructured
        assertEquals(dy.toFloat(), Overlay.SHADOW_DY_DP, 0f)
        assertEquals(sigma.toFloat(), Overlay.SHADOW_SIGMA_DP, 0f)
        assertEquals(argb(0, 0, 0, lightAlpha.toInt()), Tokens.light.overlayShadow)
        assertEquals(argb(0, 0, 0, darkAlpha.toInt()), Tokens.dark.overlayShadow)
        // The line is 1 dp, `Separator` in light and `Outline` in dark; the fill is the sheet
        // material, `Surface` in light and `Fill` in dark.
        assertTrue(dialog.contains("with_line(1.0, raised_line)"))
        assertTrue(
            Regex("""if dark \{\s*ColorRole::Outline\s*\} else \{\s*ColorRole::Separator""")
                .containsMatchIn(levels),
        )
        assertEquals(1f, Overlay.LINE_DP, 0f)
        assertEquals(Tokens.light.separator, Tokens.light.overlayLine)
        assertEquals(colors("DARK")["outline"], Tokens.dark.overlayLine)
        val materials = soft.substring(soft.indexOf("fn materials("))
        assertTrue(
            Regex("""if dark \{\s*Material::Solid\(ColorRole::Fill\)\s*\} else \{\s*surface""")
                .containsMatchIn(materials),
        )
        assertEquals(colors("LIGHT")["surface"], Tokens.light.sheet)
        assertEquals(colors("DARK")["fill"], Tokens.dark.sheet)
    }

    @Test
    fun theme_mode_picks_light_or_dark() {
        assertTrue(ThemeMode.SYSTEM.isDark(systemDark = true))
        assertFalse(ThemeMode.SYSTEM.isDark(systemDark = false))
        assertFalse(ThemeMode.LIGHT.isDark(systemDark = true))
        assertTrue(ThemeMode.DARK.isDark(systemDark = false))
        assertEquals(Tokens.dark, Tokens.colors(dark = true))
        assertEquals(Tokens.light, Tokens.colors(dark = false))
    }

    @Test
    fun theme_status_line_matches_home_rs() {
        assertEquals(
            "system dark, showing light",
            Tokens.themeStatus(systemDark = true, dark = false),
        )
        assertEquals("system light, showing light", Tokens.themeStatus(false, false))
    }
}
