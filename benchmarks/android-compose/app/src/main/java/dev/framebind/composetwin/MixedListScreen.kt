package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/**
 * The Mixed heights screen (crates/framebind-gallery/src/lists/mixed.rs): 10,000 notes in a
 * `LazyColumn` keyed by their number, each as tall as its text, and two buttons that move the list.
 * A `LazyColumn` measures the rows it shows and takes no estimate for the others.
 */
@Composable
fun MixedListScreen() {
    val list = rememberLazyListState()
    Column(Modifier.fillMaxSize()) {
        ListsBar(ListsLook.MIXED_TITLE)
        MixedButtons(list)
        // No scrollbar: a LazyColumn draws none, as the gallery on a phone.
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = list) {
            items(ListsFixtures.NOTES, key = { index -> index + 1 }) { index -> NoteRow(index + 1) }
        }
    }
}

/** "Jump to 5,000" jumps, "Back to top" animates, each with the list state's own call. */
@Composable
private fun MixedButtons(list: LazyListState) {
    val scope = rememberCoroutineScope()
    Row(
        Modifier.padding(horizontal = Tokens.space.l.dp, vertical = Tokens.space.s.dp),
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        AppButton(
            ListsLook.JUMP_LABEL,
            ButtonVariant.FILLED,
            onClick = { scope.launch { list.scrollToItem(ListsLook.JUMP_NOTE - 1) } },
        )
        AppButton(
            ListsLook.TOP_LABEL,
            ButtonVariant.TONAL,
            onClick = { scope.launch { list.animateScrollToItem(0) } },
        )
    }
}

/**
 * Note [n]: its title (Body at 500) over its sentences (Body, muted, wrapped), 4 dp apart and 16 dp
 * from the edges, and the separator under it. A note with no sentence is the title alone.
 */
@Composable
private fun NoteRow(n: Int) {
    val c = AppTheme.colors
    val body = ListsFixtures.noteBody(n)
    Column(Modifier.fillMaxWidth()) {
        Column(
            Modifier.padding(Tokens.space.l.dp),
            verticalArrangement = Arrangement.spacedBy(Tokens.space.xs.dp),
        ) {
            Text(
                ListsFixtures.noteTitle(n),
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight(ListTokens.TITLE_WEIGHT),
            )
            if (body.isNotEmpty()) {
                Text(body, style = MaterialTheme.typography.bodyLarge, color = c.onSurfaceMuted)
            }
        }
        HorizontalDivider(thickness = 1.dp, color = c.separator)
    }
}
