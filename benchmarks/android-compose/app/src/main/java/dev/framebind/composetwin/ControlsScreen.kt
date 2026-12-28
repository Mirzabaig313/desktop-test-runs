package dev.framebind.composetwin

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/** The gallery's Controls section. */
@Composable
fun ControlsScreen() {
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
    ) {
        Column {
            Text("Controls", style = MaterialTheme.typography.titleLarge)
            Text(
                "The redesign's controls in Soft",
                style = MaterialTheme.typography.bodySmall,
                color = AppTheme.colors.onSurfaceMuted,
            )
        }
        TokensCard()
        TopBarCard()
        SwitchCard()
        ChipCard()
        AvatarCard()
        GroupedListCard()
        SearchFieldCard()
        TabBarCard()
        CheckboxCard()
        RadioCard()
        SliderCard()
    }
}

@Composable
private fun TokensCard() {
    val c = AppTheme.colors
    val caption = MaterialTheme.typography.bodySmall
    AppCard {
        CardHeader(ControlsFixtures.TOKENS_TITLE, ControlsFixtures.TOKENS_STATUS)
        Text(ControlsFixtures.DISPLAY_TEXT, style = MaterialTheme.typography.headlineMedium)
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
        ) {
            Text(ControlsFixtures.NUMBER_FIGURE, style = style(Tokens.number))
            Text(ControlsFixtures.NUMBER_TEXT, style = caption, color = c.onSurfaceMuted)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp)) {
            Tile(Lucide.HOUSE, c.tileBlue)
            Tile(Lucide.LAYOUT_GRID, c.tileOrange)
            Tile(Lucide.TEXT_CURSOR_INPUT, c.tilePurple)
            Tile(Lucide.FLASK_CONICAL, c.tileIndigo)
            Tile(Lucide.LIST, c.tileGreen)
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
            verticalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
        ) {
            Swatch("Selected", c.accentTint, c.onSurface)
            Swatch("Strong tint", c.accentTintStrong, c.onSurface)
            Swatch("Pressed", c.fillPressed, c.onSurface)
            Swatch("Chip on", c.chipOn, c.onChipOn)
            Swatch("Switch on", c.switchOn, c.switchKnob)
            Swatch("Switch off", c.switchOff, c.switchKnob)
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
        ) {
            LucideIcon(Lucide.SETTINGS, 18.dp, c.icon)
            Text(ControlsFixtures.ICON_TEXT, color = c.onSurfaceFaint)
        }
    }
}

@Composable
private fun Tile(icon: IconPaths, fill: Color) {
    Row(
        Modifier
            .clip(RoundedCornerShape(Tokens.radius.s.dp))
            .background(fill)
            .padding(6.dp),
    ) {
        LucideIcon(icon, 18.dp, AppTheme.colors.onTile)
    }
}

@Composable
private fun Swatch(label: String, fill: Color, on: Color) {
    Text(
        label,
        Modifier
            .clip(RoundedCornerShape(Tokens.radius.full.dp))
            .background(fill)
            .padding(horizontal = Tokens.space.m.dp, vertical = Tokens.space.xs.dp),
        style = MaterialTheme.typography.bodySmall,
        color = on,
    )
}
