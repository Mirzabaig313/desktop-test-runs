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

/** The arrow leaves the app, as each screen opens alone here. The gallery's goes back to Lists. */
@Composable
fun ListsBar(title: String) {
    val owner = LocalOnBackPressedDispatcherOwner.current
    BackBar(title) { owner?.onBackPressedDispatcher?.onBackPressed() }
}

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
