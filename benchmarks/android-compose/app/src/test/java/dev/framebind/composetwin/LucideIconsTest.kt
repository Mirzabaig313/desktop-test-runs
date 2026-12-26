package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The twin's icon paths against the gallery's own (`icons/mod.rs`, generated from Lucide). */
class LucideIconsTest {
    private val source by lazy { FrameworkSource.read("crates/framebind-widgets/src/icons/mod.rs") }

    /** The text of `pub const NAME: IconData = IconData::new(...);` for the icon [name]. */
    private fun constantOf(name: String): String {
        val rustName = name.uppercase().replace('-', '_')
        val start = Regex("""pub const $rustName: IconData\s*=\s*IconData::new\(""").find(source)
            ?: error("no icon $name")
        return source.substring(start.range.last + 1, source.indexOf(");", start.range.last))
    }

    private fun literals(text: String): List<String> =
        Regex(""""((?:[^"\\])*)"""").findAll(text).map { it.groupValues[1] }.toList()

    @Test
    fun everyIconHasTheGalleryPathsInOrder() {
        for (icon in Lucide.ALL) {
            val parsed = literals(constantOf(icon.name))
            assertEquals(icon.name, icon.name, parsed.first())
            assertEquals(icon.name, parsed.drop(1), icon.paths)
        }
    }

    @Test
    fun everyIconIsDrawnOn24WithAStrokeOf2() {
        for (icon in Lucide.ALL) {
            val text = constantOf(icon.name)
            assertTrue(icon.name, text.contains("24.0"))
            assertTrue(icon.name, text.contains("Some(2.0)"))
        }
        assertEquals(24f, Lucide.VIEWBOX, 0f)
        assertEquals(2f, Lucide.STROKE_WIDTH, 0f)
    }

    @Test
    fun theTwinHasEveryIconTheControlsPageDraws() {
        val names = Lucide.ALL.map { it.name }.toSet()
        assertEquals(Lucide.ALL.size, names.size)
        for (needed in listOf(
            "check", "chevron-right", "ellipsis", "flask-conical", "house", "layout-grid", "list",
            "search", "settings", "star", "text-cursor-input", "x",
        )) {
            assertTrue(needed, needed in names)
        }
    }

    @Test
    fun theTwinHasEveryIconTheRedesignedPagesDraw() {
        val names = Lucide.ALL.map { it.name }.toSet()
        for (needed in listOf(
            "arrow-left", "audio-waveform", "hand", "layers", "pencil", "plug", "type",
        )) {
            assertTrue(needed, needed in names)
        }
    }
}
