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

/** The gallery's Feed (scene S2). */
@Composable
fun FeedScreen(onOpen: () -> Unit = {}) {
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
    ) {
        items(CardNumbers, key = { it }) { n -> FeedCard(n, onOpen) }
    }
}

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
        Row { AppButton(FeedModel.BUTTON, ButtonVariant.TONAL, onOpen) }
    }
}
