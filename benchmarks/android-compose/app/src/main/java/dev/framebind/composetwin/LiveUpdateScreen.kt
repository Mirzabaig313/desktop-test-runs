package dev.framebind.composetwin

import android.Manifest
import android.content.Context
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/**
 * The Live update page: the gallery's live update card (`plugins/live_update/mod.rs`) as a Compose
 * page, so the two can be compared on the phone and measured. The same buttons and the same five
 * result lines in the same order (Live update, Lock screen, Auto advance, Access, Promotion
 * page), with fixed strings only; the notification is posted with the platform classes by
 * [LiveUpdateController]. The page ends its live update when it leaves the composition.
 */
@Composable
fun LiveUpdateScreen() {
    val context = LocalContext.current
    val controller = remember { LiveUpdateController(context) }
    DisposableEffect(controller) { onDispose { controller.close() } }
    val ask = rememberNotificationRequest()
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.space.l.dp),
    ) {
        AppCard {
            CardHeader("Live update", "a phone notification")
            StartRow(controller, ask)
            StepRow(controller)
            LockRow(controller)
            EndRow(controller)
            AccessRow(controller, ask)
            SettingsRow(controller, context)
            val lines = LiveUpdateModel.resultLines(
                controller.stateLine,
                controller.lock,
                controller.autoOn,
                controller.accessLine,
                controller.pageLine,
            )
            for (line in lines) ResultLine(line)
        }
    }
}

/** Asks for the notification permission and calls the callback with the answer. */
private fun interface NotificationRequest {
    fun ask(then: (Boolean) -> Unit)
}

/**
 * The permission request: below API 33 there is none and the answer is yes, as the plugin's;
 * from API 33 the system dialog (which answers at once when the permission is already decided).
 * A second request replaces the first one's callback.
 */
@Composable
private fun rememberNotificationRequest(): NotificationRequest {
    var pending by remember { mutableStateOf<((Boolean) -> Unit)?>(null) }
    val launcher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        pending?.invoke(granted)
        pending = null
    }
    return NotificationRequest { then ->
        if (Build.VERSION.SDK_INT < REQUEST_API) {
            then(true)
        } else {
            pending = then
            launcher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}

/** `POST_NOTIFICATIONS` is a runtime permission from API 33. */
private const val REQUEST_API = 33

@Composable
private fun ButtonRow(content: @Composable () -> Unit) {
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) { content() }
}

@Composable
private fun StartRow(controller: LiveUpdateController, ask: NotificationRequest) {
    val starts = listOf(
        "Start" to Sample.PROGRESS,
        "Start journey" to Sample.JOURNEY,
        "Start countdown" to Sample.COUNTDOWN,
    )
    ButtonRow {
        for ((label, sample) in starts) {
            AppButton(label, ButtonVariant.FILLED, {
                ask.ask { granted -> controller.startAfter(sample, granted) }
            })
        }
    }
}

@Composable
private fun StepRow(controller: LiveUpdateController) {
    ButtonRow {
        AppButton("Advance", ButtonVariant.TONAL, controller::advance)
        AppButton("Advance every second", chosen(controller.autoOn), controller::toggleAuto)
    }
}

@Composable
private fun LockRow(controller: LiveUpdateController) {
    val choices = listOf(
        "Lock: hidden" to LockChoice.HIDDEN,
        "Lock: public title" to LockChoice.PUBLIC_TITLE,
        "Lock: shown" to LockChoice.SHOWN,
    )
    ButtonRow {
        for ((label, choice) in choices) {
            AppButton(label, chosen(controller.lock == choice), { controller.lock = choice })
        }
    }
}

@Composable
private fun EndRow(controller: LiveUpdateController) {
    ButtonRow {
        AppButton("End", ButtonVariant.TONAL, controller::end)
        AppButton("End all", ButtonVariant.TONAL, controller::endAll)
    }
}

@Composable
private fun AccessRow(controller: LiveUpdateController, ask: NotificationRequest) {
    ButtonRow {
        AppButton("Check access", ButtonVariant.TONAL, controller::checkAccess)
        AppButton("Allow notifications", ButtonVariant.TONAL, {
            ask.ask(controller::answerAccess)
        })
    }
}

@Composable
private fun SettingsRow(controller: LiveUpdateController, context: Context) {
    ButtonRow {
        AppButton("Promotion settings", ButtonVariant.TONAL, {
            controller.openPromotionSettings(context::startActivity, context.packageName)
        })
    }
}

/** A result line: Body text that a screen reader announces when it changes. */
@Composable
private fun ResultLine(value: String) {
    Text(
        value,
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        style = MaterialTheme.typography.bodyLarge,
    )
}

/** The look of a picked button: Filled, against the Tonal of the others. */
private fun chosen(picked: Boolean) = if (picked) ButtonVariant.FILLED else ButtonVariant.TONAL
