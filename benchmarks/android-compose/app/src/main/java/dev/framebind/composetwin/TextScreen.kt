package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

private val Paragraphs = TextPageModel.paragraphs()

/**
 * The text page (crates/framebind-gallery/src/scene_set/text_page.rs): 18 Body paragraphs with
 * 12 dp between them and 16 dp around them, in a scrolling `Column` as Home is. The page has no
 * top bar: Back is the system's.
 */
@Composable
fun TextScreen() {
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
    ) {
        for (paragraph in Paragraphs) {
            Text(paragraph, style = MaterialTheme.typography.bodyLarge)
        }
    }
}
