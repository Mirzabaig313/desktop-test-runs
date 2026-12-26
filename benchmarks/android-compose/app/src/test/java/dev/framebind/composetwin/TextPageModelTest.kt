package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Test

/** The text page's fixture, as crates/framebind-gallery/src/scene_set/text_page.rs. */
class TextPageModelTest {
    @Test
    fun theParagraphsRepeatSixTimesInOrder() {
        val all = TextPageModel.paragraphs()
        assertEquals(18, all.size)
        assertEquals(TextPageModel.PARAGRAPHS, all.take(3))
        assertEquals(TextPageModel.PARAGRAPHS, all.takeLast(3))
    }

    @Test
    fun theFixtureTextIsTheGalleries() {
        assertEquals(
            "The first paragraph of the fixture page holds plain sentences of ordinary length. " +
                "They wrap at the edge of the column and break only between words, as body " +
                "text does.",
            TextPageModel.PARAGRAPHS[0],
        )
        assertEquals(
            "A second paragraph follows with different words, so the atlas holds more than " +
                "one set of shapes: numbers such as 1234567890, punctuation, and a few longer " +
                "words like configuration and measurement.",
            TextPageModel.PARAGRAPHS[1],
        )
        assertEquals("The third paragraph is short.", TextPageModel.PARAGRAPHS[2])
    }
}
