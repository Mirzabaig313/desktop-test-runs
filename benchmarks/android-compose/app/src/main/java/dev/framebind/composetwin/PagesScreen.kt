package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

internal fun AppColors.tile(color: TileColor): Color = when (color) {
    TileColor.BLUE -> tileBlue
    TileColor.ORANGE -> tileOrange
    TileColor.PURPLE -> tilePurple
    TileColor.INDIGO -> tileIndigo
    TileColor.GREEN -> tileGreen
}

/**
 * The scrolling part of a tab root, below its large title: 16 dp at the sides and 12 dp between
 * the parts. A scrolling `Column` draws no scrollbar, as the gallery.
 */
@Composable
fun ColumnScope.ScrollingPage(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier
            .weight(1f)
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
        content = content,
    )
}

/**
 * The twelve pages as one grouped list under the label "Pages" and the count 12 (the gallery's
 * `pages_section`): a tile, the title, the subtitle, a figure on the List and the Plugins, and a
 * chevron on each row. A row is one node named by its page's title, so `compare.sh` finds the
 * List row by the label "List".
 */
@Composable
fun PagesSection(onOpen: (GalleryPage) -> Unit) {
    val colors = AppTheme.colors
    ListSection(
        HomeText.PAGES_TITLE,
        count = GalleryPage.entries.size.toString(),
        rows = GalleryPage.entries.map { page ->
            RowSpec(
                page.title,
                subtitle = page.subtitle,
                value = page.count,
                chevron = true,
                leading = Leading.TILE,
                leadingContent = { IconTile(page.icon, colors.tile(page.tile)) },
                label = page.title,
                onClick = { onOpen(page) },
            )
        },
    )
}

/** The Pages tab's root (pages.rs): a large title over the twelve rows, as on Home. */
@Composable
fun PagesScreen(onOpen: (GalleryPage) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        LargeBar(HomeText.PAGES_PAGE_TITLE)
        ScrollingPage {
            PagesSection(onOpen)
            RoomBelow()
        }
    }
}

/** The page of a tab the twin does not build (Fields, Lab): the large title and nothing else. */
@Composable
fun PlaceholderScreen(title: String) {
    Column(Modifier.fillMaxSize()) { LargeBar(title) }
}
