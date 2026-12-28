package dev.framebind.composetwin

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private fun ChipLabel.color(c: AppColors): Color = when (this) {
    ChipLabel.ON_CHIP_ON -> c.onChipOn
    ChipLabel.ON_SURFACE -> c.onSurface
    ChipLabel.ON_SURFACE_FAINT -> c.onSurfaceFaint
}

private fun ChipFill.color(c: AppColors): Color = when (this) {
    ChipFill.CHIP_ON -> c.chipOn
    ChipFill.FILL_PRESSED -> c.fillPressed
    ChipFill.SURFACE -> c.surface
}

@Composable
fun SoftChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    enabled: Boolean = true,
    icon: IconPaths? = null,
) {
    val c = AppTheme.colors
    val faded = ChipTokens.DISABLED_OPACITY
    val rest = ChipLook.label(chosen = false, usable = true).color(c)
    val chosen = ChipLook.label(chosen = true, usable = true).color(c)
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = { Text(label, style = MaterialTheme.typography.labelLarge, fontSize = ChipTokens.LABEL_SIZE.sp) },
        enabled = enabled,
        leadingIcon = icon?.let { glyph ->
            {
                val tint = ChipLook.label(selected, enabled).color(c)
                LucideIcon(glyph, ChipTokens.ICON.dp, tint)
            }
        },
        shape = CircleShape,
        colors = FilterChipDefaults.filterChipColors(
            containerColor = ChipLook.fill(chosen = false, pressed = false, usable = true).color(c),
            labelColor = rest,
            iconColor = rest,
            disabledContainerColor = ChipLook.fill(false, false, usable = false).color(c),
            disabledLabelColor = ChipLook.label(chosen = false, usable = false).color(c),
            disabledLeadingIconColor = ChipLook.label(chosen = false, usable = false).color(c),
            selectedContainerColor = ChipLook.fill(chosen = true, pressed = false, usable = true).color(c),
            disabledSelectedContainerColor = c.chipOn.copy(alpha = faded),
            selectedLabelColor = chosen,
            selectedLeadingIconColor = chosen,
        ),
        border = FilterChipDefaults.filterChipBorder(
            enabled = enabled,
            selected = selected,
            borderColor = c.outline,
            selectedBorderColor = c.chipOn,
            disabledBorderColor = c.outline,
            disabledSelectedBorderColor = c.chipOn.copy(alpha = faded),
            borderWidth = 1.dp,
            selectedBorderWidth = 1.dp,
        ),
    )
}

@Composable
fun ChipCard() {
    var choice by remember { mutableIntStateOf(0) }
    AppCard {
        CardHeader("Chips", "one choice of four")
        Row(
            Modifier
                .semantics { contentDescription = "Filter" }
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(ChipTokens.GAP.dp),
        ) {
            ControlsFixtures.FILTERS.forEachIndexed { index, name ->
                SoftChip(name, selected = choice == index, onClick = { choice = index })
            }
        }
        Text(
            "Rest, chosen, with an icon, disabled",
            style = MaterialTheme.typography.bodySmall,
            color = AppTheme.colors.onSurfaceMuted,
        )
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(ChipTokens.GAP.dp),
        ) {
            SoftChip("Rest", selected = false, onClick = {})
            SoftChip("Chosen", selected = true, onClick = {})
            SoftChip("Favourites", selected = true, onClick = {}, icon = Lucide.STAR)
            SoftChip("Disabled", selected = false, onClick = {}, enabled = false)
        }
    }
}
