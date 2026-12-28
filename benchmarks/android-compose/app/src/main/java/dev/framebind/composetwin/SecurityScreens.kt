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

/** The gallery's clipboard page. */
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

/** The gallery's overlay page, with `filterTouchesWhenObscured`. */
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
