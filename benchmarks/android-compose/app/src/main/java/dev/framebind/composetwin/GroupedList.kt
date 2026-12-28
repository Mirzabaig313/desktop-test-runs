package dev.framebind.composetwin

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick as semanticsOnClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Immutable
class RowSpec(
    val title: String,
    val subtitle: String? = null,
    val value: String? = null,
    val chevron: Boolean = false,
    val leading: Leading = Leading.NONE,
    val leadingContent: (@Composable () -> Unit)? = null,
    val selected: Boolean? = null,
    val enabled: Boolean = true,
    val switched: Boolean? = null,
    val onClick: (() -> Unit)? = null,
    val label: String? = null,
)

@Composable
fun ListSection(label: String, rows: List<RowSpec>, count: String? = null) {
    val c = AppTheme.colors
    Row(
        Modifier
            .fillMaxWidth()
            .padding(
                top = ListTokens.SECTION_GAP.dp,
                bottom = ListTokens.HEADER_GAP.dp,
                start = ListTokens.HEADER_INSET.dp,
                end = ListTokens.HEADER_INSET.dp,
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            Modifier.weight(1f),
            style = MaterialTheme.typography.bodySmall,
            fontWeight = FontWeight(ListTokens.TITLE_WEIGHT),
            color = c.onSurfaceMuted,
        )
        if (count != null) {
            Text(count, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceMuted)
        }
    }
    val shape = RoundedCornerShape(Tokens.radius.l.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(c.surface)
            .border(1.dp, c.separator, shape)
            .semantics { contentDescription = label },
    ) {
        rows.forEachIndexed { index, row ->
            if (index > 0) {
                HorizontalDivider(
                    modifier = Modifier.padding(start = ListGeometry.separatorStart(row.leading).dp),
                    thickness = 1.dp,
                    color = c.separator,
                )
            }
            ListRow(row)
        }
    }
}

@Composable
private fun ListRow(row: RowSpec) {
    val c = AppTheme.colors
    val selected = row.selected == true
    val faint = !row.enabled
    var touch = Modifier.fillMaxWidth()
    val switched = row.switched
    val onClick = row.onClick
    touch = when {
        switched != null && onClick != null ->
            touch.toggleable(
                value = switched,
                enabled = row.enabled,
                role = Role.Switch,
                onValueChange = { onClick() },
            )
        onClick != null -> touch.clickable(row.enabled, role = Role.Button, onClick = onClick)
        else -> touch
    }
    if (row.selected != null) touch = touch.semantics { this.selected = selected }
    val label = row.label
    if (label != null) {
        touch = touch.clearAndSetSemantics {
            contentDescription = label
            role = Role.Button
            if (onClick != null) semanticsOnClick { onClick(); true }
        }
    }
    ListItem(
        headlineContent = {
            Text(
                row.title,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight(ListTokens.TITLE_WEIGHT),
                color = if (faint) c.onSurfaceFaint else c.onSurface,
            )
        },
        modifier = touch,
        supportingContent = row.subtitle?.let { text ->
            {
                Text(
                    text,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (faint) c.onSurfaceFaint else c.onSurfaceMuted,
                )
            }
        },
        leadingContent = row.leadingContent?.let { slot ->
            {
                val opacity = if (faint) ListTokens.DISABLED_LEADING_OPACITY else 1f
                Box(Modifier.alpha(opacity)) { slot() }
            }
        },
        trailingContent = trailing(row, selected, faint),
        colors = ListItemDefaults.colors(
            containerColor = if (selected) c.accentTint else Color.Transparent,
        ),
        tonalElevation = 0.dp,
        shadowElevation = 0.dp,
    )
}

private fun trailing(row: RowSpec, selected: Boolean, faint: Boolean): (@Composable () -> Unit)? {
    val hasEnd = row.value != null || row.chevron || row.selected != null || row.switched != null
    if (!hasEnd) return null
    return {
        val c = AppTheme.colors
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(ListTokens.LEADING_GAP.dp),
        ) {
            row.value?.let { value ->
                Text(
                    value,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (faint) c.onSurfaceFaint else c.onSurfaceMuted,
                    maxLines = 1,
                )
            }
            if (row.chevron) {
                LucideIcon(Lucide.CHEVRON_RIGHT, ListTokens.TRAILING_ICON.dp, c.onSurfaceFaint)
            }
            if (row.selected != null) {
                val tint = if (selected) c.primary else Color.Transparent
                LucideIcon(Lucide.CHECK, ListTokens.TRAILING_ICON.dp, tint)
            }
            row.switched?.let { SoftSwitch(it, onCheckedChange = null, enabled = row.enabled) }
        }
    }
}

@Composable
fun IconTile(icon: IconPaths, fill: Color) {
    val c = AppTheme.colors
    val shape = RoundedCornerShape(ListTokens.TILE_RADIUS.dp)
    Box(
        Modifier
            .size(ListTokens.TILE_SIZE.dp)
            .clip(shape)
            .background(fill)
            .border(ListTokens.TILE_LINE.dp, c.separator, shape),
        contentAlignment = Alignment.Center,
    ) {
        LucideIcon(icon, ListTokens.TILE_ICON.dp, c.onTile)
    }
}

@Composable
fun Avatar(initials: String, selected: Boolean = false, label: String? = null) {
    val c = AppTheme.colors
    val side = ListTokens.AVATAR_SIZE.dp
    var base = Modifier.size(side)
    if (label != null) {
        base = base.semantics {
            contentDescription = label
            role = Role.Image
        }
    }
    Box(
        base
            .clip(CircleShape)
            .background(if (selected) c.primaryFill else c.surfacePressed)
            .border(1.dp, if (selected) c.primaryFill else c.separator, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        if (selected) {
            LucideIcon(Lucide.CHECK, AvatarTokens.CHECK.dp, c.onPrimary)
        } else {
            Text(
                initials,
                style = MaterialTheme.typography.labelLarge,
                fontSize = AvatarLook.initialsSize(ListTokens.AVATAR_SIZE).sp,
                fontWeight = FontWeight(AvatarTokens.INITIALS_WEIGHT),
                color = c.onSurfaceMuted,
            )
        }
    }
}
