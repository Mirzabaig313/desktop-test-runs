package dev.framebind.composetwin

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

/**
 * The Grid screen (crates/framebind-gallery/src/lists/grid.rs): 10,000 square tiles in three
 * columns, 2 dp apart, in a `LazyVerticalGrid`.
 */
@Composable
fun GridScreen() {
    val gap = Arrangement.spacedBy(ListsLook.GRID_GAP_DP.dp)
    Column(Modifier.fillMaxSize()) {
        ListsBar(ListsLook.GRID_TITLE)
        LazyVerticalGrid(
            GridCells.Fixed(ListsLook.GRID_COLUMNS),
            Modifier.weight(1f).fillMaxWidth(),
            verticalArrangement = gap,
            horizontalArrangement = gap,
        ) {
            items(ListsFixtures.TILES) { index -> Tile(index + 1) }
        }
    }
}

/** Tile [n]: its label (Body) in the middle of its fill. */
@Composable
private fun Tile(n: Int) {
    val c = AppTheme.colors
    Box(
        Modifier.aspectRatio(1f).background(c.tile(ListsFixtures.tileColor(n))),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            ListsFixtures.tileLabel(n),
            style = MaterialTheme.typography.bodyLarge,
            color = c.onTile,
        )
    }
}
