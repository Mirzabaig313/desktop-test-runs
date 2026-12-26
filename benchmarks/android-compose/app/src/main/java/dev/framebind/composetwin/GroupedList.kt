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

/**
 * One row of a grouped list (grouped_list.rs `ListRow`, switch.rs `switch_row`): a title, an
 * optional subtitle and value, a chevron, a leading slot ([leading] says which kind, for the
 * separator above the next row), a check when it can be [selected] (null: it cannot), and a
 * switch at the end when [switched] is set. A row with no [onClick] and no switch takes no touch.
 */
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
    /**
     * The name the row has for accessibility services, as one node: without it a clickable row
     * merges its title, subtitle and value. `compare.sh` finds a page's row by its title.
     */
    val label: String? = null,
)

/**
 * A section: the label in Caption at weight 500 and an optional count at the end (both muted, 4 dp
 * in from the group, 24 dp above and 8 dp below), then the group, an inset card of rows with
 * separators that start at the text of the row below. Material 3's `ListItem` makes each row; it
 * keeps its own padding and its 56 and 72 dp heights (Soft's are 56 and 68).
 */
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
    // The row's own press is Material's ripple; Soft fills the row with `FillPressed`.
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

/** The end of a row: its value, the chevron, the check of a selectable row, or the switch. */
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
                // Always laid out, so a row does not move when it is chosen.
                val tint = if (selected) c.primary else Color.Transparent
                LucideIcon(Lucide.CHECK, ListTokens.TRAILING_ICON.dp, tint)
            }
            row.switched?.let { SoftSwitch(it, onCheckedChange = null, enabled = row.enabled) }
        }
    }
}

/** A 32 dp icon tile: [icon] in the symbol colour on [fill], 9 dp corners and a 1 dp line. */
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

/**
 * An avatar (avatar.rs): a 40 dp disc on `Fill` with a 1 dp `Separator` line and two initials in
 * Label-sized 600 text in the muted colour; selected, a `PrimaryFill` disc with a white check.
 * It is an image to accessibility services only with a [label]. Material 3 has no avatar.
 */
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
