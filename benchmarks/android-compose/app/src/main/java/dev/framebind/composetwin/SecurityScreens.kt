package dev.framebind.composetwin

import android.widget.Button
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

/**
 * The clipboard page (part S task 19, G4): one button that copies a fixed fake secret and a
 * status line, so the gallery's clipboard clear can be compared with a native app's. A scrolling
 * `Column` as the other pages; fixed strings only.
 */
@Composable
fun ClipboardScreen() {
    val context = LocalContext.current
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.space.l.dp),
    ) {
        AppCard {
            CardHeader("Clipboard", "a sensitive copy")
            AppButton(
                ClipboardModel.COPY_LABEL,
                ButtonVariant.FILLED,
                { ClipboardCopy.copy(context) },
            )
            Text(
                ClipboardModel.statusLine(ClipboardCopy.state),
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.bodyLarge,
            )
        }
    }
}

/**
 * The overlay page (part S task 19, G7): a platform button under `filterTouchesWhenObscured`,
 * the way a native app protects a sensitive button, and a counter of the taps it took. A tap
 * made through another app's overlay window is dropped by the platform, so the counter does not
 * move. The button is a platform view in an `AndroidView`: Compose has no such modifier, and
 * the filter is a `View` property.
 */
@Composable
fun OverlayScreen() {
    var taps by remember { mutableIntStateOf(0) }
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.space.l.dp),
    ) {
        AppCard {
            CardHeader("Overlay", "a protected button")
            AndroidView(
                modifier = Modifier.fillMaxWidth(),
                factory = { context ->
                    Button(context).apply {
                        text = OverlayModel.BUTTON_LABEL
                        filterTouchesWhenObscured = true
                    }
                },
                update = { it.setOnClickListener { taps = OverlayModel.afterTap(taps) } },
            )
            Text(
                OverlayModel.counterLine(taps),
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.bodyLarge,
            )
        }
    }
}
