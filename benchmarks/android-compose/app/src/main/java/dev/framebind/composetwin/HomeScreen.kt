package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/**
 * The Home screen, the tab root (crates/framebind-gallery/src/home.rs, the Soft tree): the large
 * title, then in a scrolling column the subtitle, the Counter card, the Theme card with the Reduce
 * motion row, and the twelve pages as one grouped list, 16 dp at the sides and 12 dp between the
 * parts. Only the List row opens a page; the others do nothing, as the twin's Home has always done.
 */
@Composable
fun HomeScreen(theme: ThemeChoice, onOpen: (GalleryPage) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        LargeBar(HomeText.TITLE)
        ScrollingPage {
            for (section in HomeSection.entries) {
                when (section) {
                    HomeSection.SUBTITLE -> Subtitle()
                    HomeSection.COUNTER -> CounterCard()
                    HomeSection.THEME -> ThemeCard(theme)
                    HomeSection.PAGES -> PagesSection(onOpen)
                    HomeSection.ROOM -> RoomBelow()
                }
            }
        }
    }
}

/** The line under the title, in line with it: 4 dp in from the cards. */
@Composable
private fun Subtitle() {
    Text(
        GalleryPage.subtitleLine(),
        modifier = Modifier.padding(Tokens.space.xs.dp),
        style = MaterialTheme.typography.bodySmall,
        color = AppTheme.colors.onSurfaceMuted,
    )
}

/** The room under the last row, so the page ends a page margin above the window's edge. */
@Composable
fun RoomBelow() {
    Spacer(Modifier.height(Tokens.space.l.dp))
}

/** The Counter card: the count in Number type beside the title, and the two buttons under them. */
@Composable
private fun CounterCard() {
    var count by rememberSaveable { mutableIntStateOf(0) }
    AppCard(gap = Tokens.space.l) {
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.m.dp)) {
            Column(Modifier.weight(1f)) {
                Text(HomeText.COUNTER_TITLE, style = MaterialTheme.typography.titleMedium)
                Text(
                    HomeText.COUNTER_CAPTION,
                    style = MaterialTheme.typography.bodySmall,
                    color = AppTheme.colors.onSurfaceMuted,
                )
            }
            // Services announce it when it changes (the gallery's live count text).
            Text(
                count.toString(),
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                style = style(Tokens.number),
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp)) {
            AppButton(HomeText.ADD_ONE, ButtonVariant.FILLED, { if (count < Int.MAX_VALUE) count++ })
            AppButton(HomeText.RESET, ButtonVariant.TONAL, { count = 0 })
        }
    }
}

/**
 * The Theme card: the label and Material's own single-choice segmented row in Soft's colours (an
 * outlined row whose chosen segment is filled, with no sliding thumb; it reports a radio role to
 * accessibility services, as the gallery's `segmented` does, which slides a thumb),
 * then a line across the card and the Reduce motion row. The card has no padding of its own: the
 * line and the row reach its edges. The switch is the row's state only: nothing in this app
 * follows it (README, parity table).
 */
@Composable
private fun ThemeCard(theme: ThemeChoice) {
    val c = AppTheme.colors
    var reduceMotion by rememberSaveable { mutableStateOf(false) }
    EdgeCard(
        gap = Tokens.space.m,
        lines = {
            Text(HomeText.THEME_TITLE, style = MaterialTheme.typography.labelLarge)
            SingleChoiceSegmentedButtonRow(
                Modifier.fillMaxWidth().semantics { contentDescription = HomeText.THEME_LABEL },
            ) {
                THEME_BUTTONS.forEachIndexed { index, (name, mode) ->
                    SegmentedButton(
                        selected = theme.mode == mode,
                        onClick = { theme.choose(mode) },
                        shape = SegmentedButtonDefaults.itemShape(index, THEME_BUTTONS.size),
                        colors = SegmentedButtonDefaults.colors(
                            activeContainerColor = c.segmentThumb,
                            activeContentColor = c.onSurface,
                            activeBorderColor = c.separator,
                            inactiveContainerColor = c.segmentTrack,
                            inactiveContentColor = c.onSegmentTrack,
                            inactiveBorderColor = c.separator,
                        ),
                        icon = {},
                    ) {
                        Text(name, style = MaterialTheme.typography.labelLarge)
                    }
                }
            }
        },
        rows = {
            SoftSwitchRow(
                HomeText.REDUCE_MOTION,
                reduceMotion,
                { reduceMotion = it },
                subtitle = HomeText.REDUCE_MOTION_HINT,
            )
        },
    )
}

private val THEME_BUTTONS = HomeText.THEME_NAMES.zip(ThemeMode.entries)
