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

/** The gallery's sheets page (scene S3). */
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

@Composable
private fun BoxScope.Sheet(onDone: () -> Unit) {
    Column(
        Modifier
            .align(Alignment.BottomCenter)
            .fillMaxWidth()
            .fillMaxHeight(SheetsModel.SHEET_FRACTION)
            .background(AppTheme.colors.surface)
            .pointerInput(Unit) { detectTapGestures { } }
            .padding(Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        Text(SheetsModel.SHEET_TITLE, style = MaterialTheme.typography.titleMedium)
        Text(SheetsModel.SHEET_BODY, style = MaterialTheme.typography.bodyLarge)
        AppButton(SheetsModel.SHEET_BUTTON, ButtonVariant.FILLED, onDone, Modifier.fillMaxWidth())
    }
}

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
