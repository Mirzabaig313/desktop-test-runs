package dev.framebind.composetwin

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider

/**
 * What the sheets page draws over the feed (crates/framebind-gallery/src/scene_set/sheets.rs,
 * scene S3), placed in the activity's root box, outside the safe-area padding: the opaque sheet
 * over the lower 60% of the window, system bars included, and the dialog that its "Done" opens.
 * The page starts with the sheet shown and the dialog closed. With [island] the dialog is the
 * island dialog ([IslandDialog]) in this window instead of a platform dialog window.
 */
@Composable
fun BoxScope.SheetsOverlay(island: Boolean = false) {
    var dialogOpen by remember { mutableStateOf(false) }
    Sheet { dialogOpen = true }
    if (island) {
        IslandDialog(dialogOpen) { dialogOpen = false }
    } else if (dialogOpen) {
        FixtureDialog { dialogOpen = false }
    }
}

/** An opaque Surface box with square corners, padding 16 dp and 8 dp between its children. */
@Composable
private fun BoxScope.Sheet(onDone: () -> Unit) {
    Column(
        Modifier
            .align(Alignment.BottomCenter)
            .fillMaxWidth()
            .fillMaxHeight(SheetsModel.SHEET_FRACTION)
            .background(AppTheme.colors.surface)
            // Touches on the sheet are the sheet's: the feed under it does not scroll.
            .pointerInput(Unit) { detectTapGestures { } }
            .padding(Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        Text(SheetsModel.SHEET_TITLE, style = MaterialTheme.typography.titleMedium)
        Text(SheetsModel.SHEET_BODY, style = MaterialTheme.typography.bodyLarge)
        // A direct child of the gallery's column stretches to its width, as here.
        AppButton(SheetsModel.SHEET_BUTTON, ButtonVariant.FILLED, onDone, Modifier.fillMaxWidth())
    }
}

/**
 * A Material 3 `Surface` card in a platform dialog window, with the gallery's `dialog` look:
 * 20 dp corners (the overlay level's), a 1 dp line, the sheet fill, a 24 dp `Modifier.shadow` in the overlay colour, 24 dp padding, 16 dp between title, body and button, at most 560
 * dp wide and 16 dp inside the safe area, over a full-window scrim of the theme's scrim colour.
 * The window's own dim is off so the scrim colour is the only dimming. A tap on the scrim and
 * Back close it.
 */
@Composable
private fun FixtureDialog(onClose: () -> Unit) {
    Dialog(
        onDismissRequest = onClose,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val window = (LocalView.current.parent as? DialogWindowProvider)?.window
        SideEffect { window?.setDimAmount(0f) }
        Box(
            Modifier
                .fillMaxSize()
                .background(AppTheme.colors.scrim)
                .pointerInput(Unit) { detectTapGestures { onClose() } }
                .safeDrawingPadding()
                .padding(Tokens.space.l.dp),
            contentAlignment = Alignment.Center,
        ) {
            DialogCard(onClose)
        }
    }
}

/**
 * The dialog's card, as the platform dialog has it and as the island dialog has it once settled.
 * While the island moves ([settled] false) the card draws no background and no shadow of its own
 * (the shape behind it is drawn by [IslandDialog]), its content is drawn at [contentAlpha], and
 * "Close" takes no touch while [closeEnabled] is false.
 */
@Composable
internal fun DialogCard(
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
    closeEnabled: Boolean = true,
    settled: Boolean = true,
    contentAlpha: (() -> Float)? = null,
) {
    val c = AppTheme.colors
    val shape = RoundedCornerShape(Tokens.radius.xl.dp)
    Surface(
        modifier = modifier
            .widthIn(max = SheetsModel.DIALOG_MAX_WIDTH_DP.dp)
            .fillMaxWidth()
            .then(
                if (settled) {
                    Modifier.shadow(
                        Overlay.ELEVATION_DP.dp,
                        shape,
                        clip = false,
                        ambientColor = c.overlayShadow,
                        spotColor = c.overlayShadow,
                    )
                } else {
                    Modifier
                },
            )
            .semantics { paneTitle = SheetsModel.DIALOG_TITLE }
            // A tap on the card is not a tap on the scrim.
            .pointerInput(Unit) { detectTapGestures { } },
        shape = shape,
        color = if (settled) c.sheet else Color.Transparent,
        contentColor = c.onSurface,
        border = if (settled) BorderStroke(Overlay.LINE_DP.dp, c.overlayLine) else null,
    ) {
        Column(
            Modifier
                .then(
                    if (contentAlpha == null) {
                        Modifier
                    } else {
                        Modifier.graphicsLayer {
                            alpha = contentAlpha()
                            // The gallery draws no group opacity: no offscreen layer here either.
                            compositingStrategy = CompositingStrategy.ModulateAlpha
                        }
                    },
                )
                .padding(Tokens.space.xl.dp),
            verticalArrangement = Arrangement.spacedBy(Tokens.space.l.dp),
        ) {
            Text(SheetsModel.DIALOG_TITLE, style = MaterialTheme.typography.titleMedium)
            Text(SheetsModel.DIALOG_BODY, style = MaterialTheme.typography.bodyLarge)
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp, Alignment.End),
            ) {
                AppButton(
                    SheetsModel.DIALOG_BUTTON,
                    ButtonVariant.TEXT,
                    onClose,
                    enabled = closeEnabled,
                )
            }
        }
    }
}
