package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

private val CardNumbers = (1..FeedModel.CARDS).toList()

/**
 * The Feed page (crates/framebind-gallery/src/scene_set/feed.rs, scene S2): a vertical scroll of
 * 12 cards with 12 dp between them and 16 dp around them. It is a `LazyColumn`, which is what a
 * Compose developer writes for a feed; the gallery builds all 12 cards, a `LazyColumn` composes
 * the ones on screen and a little more. The page has no top bar: the gallery's scene has none.
 */
@Composable
fun FeedScreen(onOpen: () -> Unit = {}) {
    // No scrollbar: a LazyColumn draws none, as the gallery.
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
    ) {
        items(CardNumbers, key = { it }) { n -> FeedCard(n, onOpen) }
    }
}

/** A card: the title (Headline), two Body lines, the second muted, and one Tonal button. */
@Composable
private fun FeedCard(n: Int, onOpen: () -> Unit) {
    AppCard {
        Text(FeedModel.title(n), style = MaterialTheme.typography.titleMedium)
        Text(FeedModel.FIRST_LINE, style = MaterialTheme.typography.bodyLarge)
        Text(
            FeedModel.SECOND_LINE,
            style = MaterialTheme.typography.bodyLarge,
            color = AppTheme.colors.onSurfaceMuted,
        )
        // Does nothing on the plain feed and on the sheets page, as the gallery's button; on the
        // transition page it pushes the text page.
        Row { AppButton(FeedModel.BUTTON, ButtonVariant.TONAL, onOpen) }
    }
}
