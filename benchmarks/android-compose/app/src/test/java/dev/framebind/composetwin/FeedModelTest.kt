package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Test

class FeedModelTest {
    @Test
    fun theFeedHoldsTwelveCardsTitledInOrder() {
        assertEquals(12, FeedModel.CARDS)
        assertEquals("Card 1", FeedModel.title(1))
        assertEquals("Card 12", FeedModel.title(FeedModel.CARDS))
    }

    @Test
    fun theFixtureLinesAreTheGalleriesLines() {
        assertEquals(
            "A first line of fixed fixture text, long enough to wrap once.",
            FeedModel.FIRST_LINE,
        )
        assertEquals("A second line, shorter.", FeedModel.SECOND_LINE)
        assertEquals("Open", FeedModel.BUTTON)
    }
}
