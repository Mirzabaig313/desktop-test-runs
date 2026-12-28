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

@Composable
fun PlaceholderScreen(title: String) {
    Column(Modifier.fillMaxSize()) { LargeBar(title) }
}
