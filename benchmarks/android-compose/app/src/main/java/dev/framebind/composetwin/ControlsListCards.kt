package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.unit.dp

/** The grouped list card: a section of four rows and a section with a switch row. */
@Composable
fun GroupedListCard() {
    val c = AppTheme.colors
    var taps by remember { mutableStateOf(0) }
    var chosen by remember { mutableStateOf(false) }
    var reduce by remember { mutableStateOf(false) }
    AppCard {
        CardHeader("Grouped list", "tap a row, or Tab and Enter")
        ListSection(
            "States",
            count = "4",
            rows = listOf(
                RowSpec(
                    "Rest", subtitle = "Tile, subtitle, value, chevron", value = taps.toString(),
                    chevron = true, leading = Leading.TILE,
                    leadingContent = { IconTile(Lucide.LIST, c.tileOrange) },
                    onClick = { taps++ },
                ),
                RowSpec(
                    "Selectable", subtitle = "A tap chooses it", leading = Leading.TILE,
                    leadingContent = { IconTile(Lucide.STAR, c.tilePurple) },
                    selected = chosen, onClick = { chosen = !chosen },
                ),
                RowSpec("Plain text", subtitle = "No tap, no focus stop"),
                RowSpec(
                    "Disabled", subtitle = "Faint text, no tap", leading = Leading.TILE,
                    leadingContent = { IconTile(Lucide.SETTINGS, c.tileGreen) },
                    enabled = false, onClick = {},
                ),
            ),
        )
        ListSection(
            "With a switch",
            rows = listOf(
                RowSpec(
                    "Reduce motion", subtitle = "Shorter, simpler transitions", switched = reduce,
                    onClick = { reduce = !reduce },
                ),
                RowSpec("Theme", value = "System", chevron = true, onClick = {}),
            ),
        )
        Text(
            "A press fills the row; Tab shows the focus ring.",
            style = MaterialTheme.typography.bodySmall,
            color = c.onSurfaceMuted,
        )
    }
}

/** The avatar card: three rows with an avatar each, and a labelled avatar beside a caption. */
@Composable
fun AvatarCard() {
    val c = AppTheme.colors
    var chosen by remember { mutableStateOf(false) }
    AppCard {
        CardHeader("Avatar", "tap the first row")
        ListSection(
            "People",
            rows = listOf(
                RowSpec(
                    "Ana Brown", subtitle = "Tap to select", leading = Leading.AVATAR,
                    leadingContent = { Avatar("AB", selected = chosen) },
                    selected = chosen, onClick = { chosen = !chosen },
                ),
                RowSpec(
                    "Ben Cole", subtitle = "At rest", leading = Leading.AVATAR,
                    leadingContent = { Avatar("BC") },
                ),
                RowSpec(
                    "Cy Diaz", subtitle = "Always selected", leading = Leading.AVATAR,
                    leadingContent = { Avatar("CD", selected = true) }, selected = true,
                ),
            ),
        )
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
        ) {
            Avatar("DE", selected = true, label = "Dana Evans, selected")
            Text(
                "A labelled avatar is an image for a screen reader.",
                style = MaterialTheme.typography.bodySmall,
                color = c.onSurfaceMuted,
            )
        }
    }
}
