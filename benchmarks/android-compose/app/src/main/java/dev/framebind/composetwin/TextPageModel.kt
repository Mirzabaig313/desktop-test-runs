package dev.framebind.composetwin

object TextPageModel {
    val PARAGRAPHS = listOf(
        "The first paragraph of the fixture page holds plain sentences of ordinary length. " +
            "They wrap at the edge of the column and break only between words, as body text " +
            "does.",
        "A second paragraph follows with different words, so the atlas holds more than one set " +
            "of shapes: numbers such as 1234567890, punctuation, and a few longer words like " +
            "configuration and measurement.",
        "The third paragraph is short.",
    )

    private const val REPEATS = 6

    fun paragraphs(): List<String> =
        List(PARAGRAPHS.size * REPEATS) { PARAGRAPHS[it % PARAGRAPHS.size] }
}
