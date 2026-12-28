package dev.framebind.composetwin

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

private enum class EntryType { HEADER, ROW }

@Composable
fun SectionsScreen() {
    Column(Modifier.fillMaxSize()) {
        ListsBar(ListsLook.SECTIONS_TITLE)
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            for (hour in ListsFixtures.HOURS) {
                stickyHeader(contentType = EntryType.HEADER) {
                    HourHeader(ListsFixtures.headerText(hour.day, hour.hour))
                }
                items(hour.rows, contentType = { EntryType.ROW }) { index ->
                    TwoLineRow(hour.firstRow + index)
                }
            }
        }
    }
}

@Composable
private fun HourHeader(words: String) {
    val c = AppTheme.colors
    Box(
        Modifier
            .fillMaxWidth()
            .background(c.background)
            .heightIn(min = ListsLook.HEADER_DP.dp)
            .padding(horizontal = Tokens.space.l.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(
            words,
            Modifier.semantics { heading() },
            style = MaterialTheme.typography.bodySmall,
            color = c.onSurfaceMuted,
        )
    }
}
