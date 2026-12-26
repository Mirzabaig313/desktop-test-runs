package dev.framebind.composetwin

import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/**
 * The top bar of a Lists screen. The twin opens each screen alone, so the bar's arrow does what the
 * system's Back does there: it leaves the app. The gallery's goes back to its Lists page.
 */
@Composable
fun ListsBar(title: String) {
    val owner = LocalOnBackPressedDispatcherOwner.current
    BackBar(title) { owner?.onBackPressedDispatcher?.onBackPressed() }
}

/**
 * Row [id] of the List page as the Pull to refresh and Sections screens show it (the gallery's
 * `list_row(title).subtitle(subtitle)`): the title (Body at 500) over the subtitle (Caption,
 * muted), 68 dp or more, 16 dp at the sides, with no fill, no separator and no touch.
 */
@Composable
fun TwoLineRow(id: Int) {
    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(min = ListGeometry.rowHeight(twoLines = true).dp)
            .padding(horizontal = ListTokens.ROW_PADDING.dp, vertical = Tokens.space.xs.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            ListData.title(id),
            style = MaterialTheme.typography.bodyLarge,
            fontWeight = FontWeight(ListTokens.TITLE_WEIGHT),
        )
        Text(
            ListData.subtitle(id),
            style = MaterialTheme.typography.bodySmall,
            color = AppTheme.colors.onSurfaceMuted,
        )
    }
}
