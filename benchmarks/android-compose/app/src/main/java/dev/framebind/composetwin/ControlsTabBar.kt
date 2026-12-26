package dev.framebind.composetwin

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

private fun TabColor.color(c: AppColors): Color = when (this) {
    TabColor.PRIMARY -> c.primary
    TabColor.ON_SURFACE -> c.onSurface
    TabColor.ON_SURFACE_MUTED -> c.onSurfaceMuted
}

/**
 * Soft's attached tab bar on Material 3's `NavigationBar`: `Surface`, a 1 dp `Separator` line on
 * top (drawn over the bar's first dp, as the gallery's line takes the top of its 80 dp), icons
 * of 22 dp, labels of 12 sp at weight 500. The chosen tab's icon is `Primary` and its label
 * `OnSurface`; the others are `OnSurfaceMuted`. Material's own indicator is 64 x 32 dp and has no
 * size parameter, so it is left transparent (it stays as the ripple's shape) and the 56 x 30 dp
 * `AccentTint` pill is drawn around the icon. The bar takes no window insets: the page pads the
 * system bars already, so it rests above the gesture inset.
 */
@Composable
fun SoftTabBar(
    tabs: List<Pair<String, IconPaths>>,
    selected: Int,
    onOpen: (Int) -> Unit,
) {
    val c = AppTheme.colors
    val label = style(
        TypeStyle(TabBarTokens.LABEL_SIZE, Tokens.type.label.lineHeight, TabBarTokens.LABEL_WEIGHT),
    )
    Box(Modifier.fillMaxWidth().semantics { contentDescription = "Tabs" }) {
        NavigationBar(
            containerColor = c.surface,
            contentColor = c.onSurface,
            tonalElevation = 0.dp,
            windowInsets = WindowInsets(0, 0, 0, 0),
        ) {
            tabs.forEachIndexed { index, (name, icon) ->
                val chosen = index == selected
                NavigationBarItem(
                    selected = chosen,
                    onClick = { onOpen(index) },
                    icon = {
                        Box(
                            Modifier
                                .size(TabBarTokens.PILL_WIDTH.dp, TabBarTokens.PILL_HEIGHT.dp)
                                .clip(CircleShape)
                                .background(if (chosen) c.accentTint else Color.Transparent),
                            contentAlignment = Alignment.Center,
                        ) {
                            LucideIcon(icon, TabBarTokens.ICON.dp, TabBarLook.icon(chosen).color(c))
                        }
                    },
                    label = { Text(name, style = label, maxLines = 1) },
                    colors = NavigationBarItemDefaults.colors(
                        selectedIconColor = c.primary,
                        selectedTextColor = c.onSurface,
                        indicatorColor = Color.Transparent,
                        unselectedIconColor = c.onSurfaceMuted,
                        unselectedTextColor = c.onSurfaceMuted,
                    ),
                )
            }
        }
        HorizontalDivider(
            Modifier.align(Alignment.TopStart),
            thickness = TabBarTokens.LINE.dp,
            color = c.separator,
        )
    }
}

/** The tab bar's card: the open tab's number, the bar and a button that hides and shows it. */
@Composable
fun TabBarCard() {
    var state by remember { mutableStateOf(TabBarState()) }
    AppCard {
        CardHeader("Tab bar", "four tabs")
        // Caption in the default text colour, as the gallery's line (not the muted `caption`).
        Text(state.openText(), style = MaterialTheme.typography.bodySmall)
        if (!state.hidden) {
            SoftTabBar(ControlsFixtures.TAB_BAR_TABS, state.selected) { state = state.open(it) }
        }
        Text(
            "Hidden while the keyboard is up",
            style = MaterialTheme.typography.bodySmall,
            color = AppTheme.colors.onSurfaceMuted,
        )
        AppButton("Hide or show the bar", ButtonVariant.FILLED, { state = state.toggled() })
    }
}
