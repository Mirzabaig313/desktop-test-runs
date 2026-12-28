package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.LargeTopAppBar
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

private const val BAR_ICON_DP = 20f

/** The gallery's large title on Material 3's `LargeTopAppBar`, which here never collapses. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LargeBar(
    title: String,
    subtitle: String? = null,
    actions: List<Pair<IconPaths, String>> = emptyList(),
    onAction: () -> Unit = {},
) {
    val c = AppTheme.colors
    LargeTopAppBar(
        title = {
            Column {
                Text(title, style = MaterialTheme.typography.headlineMedium)
                if (subtitle != null) {
                    Text(subtitle, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceMuted)
                }
            }
        },
        actions = {
            for ((icon, label) in actions) {
                IconButton(onClick = onAction) { LucideIcon(icon, BAR_ICON_DP.dp, c.primary, label) }
            }
        },
        windowInsets = WindowInsets(0, 0, 0, 0),
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = Color.Transparent,
            scrolledContainerColor = Color.Transparent,
            titleContentColor = c.onSurface,
            actionIconContentColor = c.primary,
        ),
    )
}

@Composable
private fun StandardBar(
    title: String,
    subtitle: String? = null,
    actions: List<Pair<IconPaths, String>> = emptyList(),
    onAction: () -> Unit = {},
) {
    val c = AppTheme.colors
    Row(
        Modifier.padding(horizontal = Tokens.space.l.dp, vertical = Tokens.space.s.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceMuted)
            }
        }
        for ((icon, label) in actions) {
            IconButton(onClick = onAction) { LucideIcon(icon, BAR_ICON_DP.dp, c.primary, label) }
        }
    }
}

@Composable
fun TopBarCard() {
    val muted = AppTheme.colors.onSurfaceMuted
    val caption = MaterialTheme.typography.bodySmall
    var taps by remember { mutableStateOf(TopBarTaps()) }
    val tap = { taps = taps.tapped() }
    AppCard {
        CardHeader("Top bar", "standard and large")
        Text(taps.text(), style = caption)
        Text("Standard", style = caption, color = muted)
        StandardBar("Details")
        Text("Standard, a subtitle and two buttons", style = caption, color = muted)
        StandardBar(
            "Inbox",
            subtitle = "3 unread",
            actions = listOf(Lucide.SEARCH to "Search", Lucide.REFRESH_CW to "Refresh"),
            onAction = tap,
        )
        Text("Large title", style = caption, color = muted)
        LargeBar("Gallery")
        Text("Large title, a subtitle and two buttons", style = caption, color = muted)
        LargeBar(
            "Gallery",
            subtitle = "9 pages and 2 plugins",
            actions = listOf(Lucide.SEARCH to "Search", Lucide.ELLIPSIS to "More"),
            onAction = tap,
        )
    }
}
