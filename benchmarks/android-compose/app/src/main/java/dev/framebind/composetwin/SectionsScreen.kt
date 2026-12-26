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

/** What a `LazyColumn` may reuse an entry's composition for: another entry of the same type. */
private enum class EntryType { HEADER, ROW }

/**
 * The Sections screen (crates/framebind-gallery/src/lists/sections.rs): the List page's 10,000 rows
 * under the hour their time falls in, each hour a `stickyHeader` and its rows in a `LazyColumn`.
 */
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

/**
 * An hour's header: its text (Caption, muted), 32 dp or taller, on the page's background, which
 * covers the rows that scroll under it. A heading to accessibility services.
 */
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
