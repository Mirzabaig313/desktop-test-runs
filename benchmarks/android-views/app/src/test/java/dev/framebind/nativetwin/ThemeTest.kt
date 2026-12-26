package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The twin's tokens against the framework's own (soft.rs for the colours and the type scale,
 * theme.rs for the spacing and the radii), so a token change there fails here.
 */
class ThemeTest {
    private val theme: String by lazy { RepoSource.read("crates/framebind-widgets/src/theme.rs") }
    private val soft: String by lazy { RepoSource.read("crates/framebind-widgets/src/soft.rs") }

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

    private fun twin(c: Colors) = mapOf(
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
    )

    /** What the twin copies of a theme's [colors]: the roles it uses, no others. */
    private fun copied(name: String): Map<String, Int> {
        val all = colors(name)
        return twin(Tokens.light).keys.associateWith { all[it] ?: error("no field $it in $name") }
    }

    @Test
    fun tokens_match_the_framework() {
        assertEquals(copied("LIGHT"), twin(Tokens.light))
        assertEquals(copied("DARK"), twin(Tokens.dark))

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
        val ours = listOf(t.title, t.headline, t.body, t.label, t.caption)
            .map { Triple(it.size, it.lineHeight, it.weight) }
        assertEquals(scale, ours)

        val s = Tokens.space
        assertEquals(
            numbers("SPACE"),
            mapOf("xs" to s.xs, "s" to s.s, "m" to s.m, "l" to s.l, "xl" to s.xl),
        )
        val r = Tokens.radius
        assertEquals(numbers("RADIUS"), mapOf("s" to r.s, "m" to r.m, "l" to r.l, "full" to r.full))

        val minTouch = Regex("""pub const MIN_TOUCH_DP: f32 = ([\d.]+);""")
        val m = minTouch.find(RepoSource.read("crates/framebind-widgets/src/button.rs"))
        assertTrue("MIN_TOUCH_DP in button.rs", m != null)
        assertEquals(m!!.groupValues[1].toFloat(), Tokens.MIN_TOUCH_DP, 0f)
    }

    @Test
    fun colors_pick_light_or_dark() {
        assertEquals(Tokens.light, Tokens.colors(dark = false))
        assertEquals(Tokens.dark, Tokens.colors(dark = true))
        assertEquals(0x6609090B, Tokens.light.scrim)
    }
}
