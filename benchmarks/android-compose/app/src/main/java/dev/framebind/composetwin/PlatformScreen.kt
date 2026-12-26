package dev.framebind.composetwin

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ContentResolver
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.os.Build
import android.provider.Settings
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import java.io.FileInputStream
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The Platform page (`--es open platform`): the gallery's Platform cards (its Plugins page) made
 * with direct platform calls, for rule 17's service comparison: the actions (`ACTION_VIEW` with
 * `CATEGORY_BROWSABLE`, `Intent.createChooser`, `View.performHapticFeedback`,
 * `ACTION_APPLICATION_DETAILS_SETTINGS`), the values (`LocalConfiguration`'s locale, the
 * activity's lifecycle, `filesDir`, `cacheDir` and `noBackupFilesDir`, `PackageInfo`, `Build`,
 * the dynamic schemes' primaries), the notification permission, `ConnectivityManager`'s default
 * network ([PlatformConnectivityCard]) and a document picked with `OpenDocument`
 * ([PlatformFileCard]).
 * The texts are [PlatformModel]'s. Nothing is logged.
 */
@Composable
fun PlatformScreen() {
    val accent = rememberSystemAccent()
    var useAccent by remember { mutableStateOf(false) }
    val dark = isSystemInDarkTheme()
    // The "Use system accent" switch sets this page's accent, as the gallery's sets its look's.
    val fill = accent?.takeIf { useAccent }?.let { Color(if (dark) it.dark else it.light) }
        ?: AppTheme.colors.primaryFill
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.space.l.dp),
        verticalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
    ) {
        Text("Platform", style = MaterialTheme.typography.headlineSmall)
        ActionsCard(fill)
        ValuesCard(accent, useAccent) { useAccent = it }
        PermissionCard(fill)
        PlatformConnectivityCard()
        PlatformFileCard(fill)
    }
}

/** The light and dark primaries of the dynamic schemes (API 31 and later). */
private class SystemAccent(val light: Int, val dark: Int)

/** The dynamic schemes' primaries, read again on a configuration change; null below API 31. */
@Composable
private fun rememberSystemAccent(): SystemAccent? {
    val activity = LocalActivity.current ?: return null
    val configuration = LocalConfiguration.current
    return remember(configuration) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            null
        } else {
            SystemAccent(
                dynamicLightColorScheme(activity).primary.toArgb(),
                dynamicDarkColorScheme(activity).primary.toArgb(),
            )
        }
    }
}

/** A Filled button of this page, in the page's accent [fill]. */
@Composable
private fun PlatformButton(label: String, fill: Color, onClick: () -> Unit) {
    Button(
        onClick = onClick,
        modifier = Modifier.heightIn(min = Tokens.MIN_TOUCH_DP.dp),
        shape = RoundedCornerShape(Tokens.radius.m.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = fill,
            contentColor = AppTheme.colors.onPrimary,
        ),
    ) { Text(label, maxLines = 1) }
}

/** One line of a card, in Body. */
@Composable
private fun PlatformLine(text: String) {
    Text(text, style = MaterialTheme.typography.bodyLarge)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ActionsCard(fill: Color) {
    val activity = LocalActivity.current
    val view = LocalView.current
    AppCard {
        CardHeader("Platform actions", "host requests")
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
            verticalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
        ) {
            PlatformButton("Open link", fill) { activity?.let { openLink(it, view) } }
            PlatformButton("Share text", fill) { activity?.let { shareText(it, view) } }
            PlatformModel.HAPTICS.forEachIndexed { index, label ->
                PlatformButton(label, fill) {
                    PlatformModel.hapticConstant(index, Build.VERSION.SDK_INT)
                        ?.let { view.performHapticFeedback(it) }
                }
            }
            PlatformButton("Open app settings", fill) {
                activity?.let { openAppSettings(it, view) }
            }
        }
    }
}

/** Opens [PlatformModel.LINK] with the app that handles it, browsable components only. */
private fun openLink(activity: Activity, view: View) {
    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(PlatformModel.LINK))
        .addCategory(Intent.CATEGORY_BROWSABLE)
    startOrRefuse(activity, view, intent)
}

/** The system share sheet with [PlatformModel.SHARE_TEXT] as plain text. */
private fun shareText(activity: Activity, view: View) {
    val send = Intent(Intent.ACTION_SEND)
        .setType("text/plain")
        .putExtra(Intent.EXTRA_TEXT, PlatformModel.SHARE_TEXT)
    startOrRefuse(activity, view, Intent.createChooser(send, null))
}

/** The app's own page of the system settings. */
private fun openAppSettings(activity: Activity, view: View) {
    val intent = Intent(
        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
        Uri.fromParts("package", activity.packageName, null),
    )
    startOrRefuse(activity, view, intent)
}

/**
 * Starts [intent]; a start no app takes or the system refuses plays the gallery host's refusal
 * feedback (a buzz and the "invalid key" click) instead of failing.
 */
private fun startOrRefuse(activity: Activity, view: View, intent: Intent) {
    try {
        activity.startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        refuse(view)
    } catch (_: SecurityException) {
        refuse(view)
    }
}

private fun refuse(view: View) {
    view.performHapticFeedback(HapticFeedbackConstants.REJECT)
    view.context.getSystemService(AudioManager::class.java)
        ?.playSoundEffect(AudioManager.FX_KEYPRESS_INVALID)
}

/** The facts the activity knows at start, read once. */
private class StartValues(val folders: String, val version: String, val device: String)

private fun readStartValues(activity: Activity): StartValues {
    val folders = listOf(activity.filesDir, activity.cacheDir, activity.noBackupFilesDir)
        .joinToString(", ") { it.name }
    val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        activity.packageManager.getPackageInfo(
            activity.packageName,
            PackageManager.PackageInfoFlags.of(0),
        )
    } else {
        @Suppress("DEPRECATION")
        activity.packageManager.getPackageInfo(activity.packageName, 0)
    }
    val version = PlatformModel.versionText(info.versionName, info.longVersionCode)
    val device = PlatformModel.deviceText(
        Build.VERSION.RELEASE,
        Build.VERSION.SDK_INT,
        Build.MANUFACTURER,
        Build.MODEL,
    )
    return StartValues(folders, version, device)
}

@Composable
private fun ValuesCard(accent: SystemAccent?, useAccent: Boolean, choose: (Boolean) -> Unit) {
    val activity = LocalActivity.current ?: return
    val start = remember(activity) { readStartValues(activity) }
    val locale = LocalConfiguration.current.locales[0].toLanguageTag()
    val lifecycle = rememberLifecycleState(activity)
    EdgeCard(
        gap = Tokens.space.s,
        lines = {
            CardHeader("Platform values", "host values")
            PlatformLine("Locale: $locale")
            PlatformLine("Lifecycle: ${PlatformModel.lifecycleWord(lifecycle)}")
            PlatformLine("Folders: ${start.folders}")
            PlatformLine("App version: ${start.version}")
            PlatformLine("Device: ${start.device}")
            if (accent == null) {
                PlatformLine("Accent: none")
            } else {
                AccentLine("Accent light", accent.light)
                AccentLine("Accent dark", accent.dark)
            }
        },
        rows = { SoftSwitchRow("Use system accent", useAccent, choose) },
    )
}

@Composable
private fun AccentLine(name: String, argb: Int) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        Box(
            Modifier
                .size(SWATCH_DP.dp)
                .background(Color(argb), RoundedCornerShape(Tokens.radius.s.dp)),
        )
        PlatformLine("$name: ${PlatformModel.hex(argb)}")
    }
}

private const val SWATCH_DP = 24

/** The activity's lifecycle as the gallery's three states, followed while the page shows. */
@Composable
private fun rememberLifecycleState(activity: Activity): LifecycleState {
    val owner = activity as? LifecycleOwner ?: return LifecycleState.ACTIVE
    var state by remember { mutableStateOf(lifecycleState(owner.lifecycle.currentState)) }
    DisposableEffect(owner) {
        val observer = LifecycleEventObserver { source, _ ->
            state = lifecycleState(source.lifecycle.currentState)
        }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer) }
    }
    return state
}

/** Resumed is active, started (paused: a dialog over it) inactive, anything less background. */
private fun lifecycleState(state: Lifecycle.State): LifecycleState = when {
    state.isAtLeast(Lifecycle.State.RESUMED) -> LifecycleState.ACTIVE
    state.isAtLeast(Lifecycle.State.STARTED) -> LifecycleState.INACTIVE
    else -> LifecycleState.BACKGROUND
}

/**
 * The notification permission's card, the twin of the gallery's Permission card (the demo
 * plugin's notification access): "Check notification access" reads the state, "Ask for
 * access" asks through the system dialog and reads the answer with the permission base's rule
 * ([PlatformModel.refusal]), and "Open app settings" shows while it is blocked. Below API 33
 * the permission is granted at install, so both read granted.
 */
@Composable
private fun PermissionCard(fill: Color) {
    val activity = LocalActivity.current ?: return
    val view = LocalView.current
    var access by remember { mutableStateOf<Access?>(null) }
    var refusedEarlier by remember { mutableStateOf(false) }
    var rationaleBefore by remember { mutableStateOf(false) }
    val launcher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        access = if (granted) {
            Access.GRANTED
        } else {
            val after = activity.shouldShowRequestPermissionRationale(NOTIFICATIONS)
            PlatformModel.refusal(rationaleBefore, after, refusedEarlier)
                .also { refusedEarlier = true }
        }
    }
    AppCard {
        CardHeader("Permission", "notifications")
        PlatformLine("Access: ${access?.word ?: "not read"}")
        PlatformButton("Check notification access", fill) { access = notificationAccess(activity) }
        PlatformButton("Ask for access", fill) {
            if (notificationAccess(activity) == Access.GRANTED) {
                access = Access.GRANTED
            } else {
                rationaleBefore = activity.shouldShowRequestPermissionRationale(NOTIFICATIONS)
                launcher.launch(NOTIFICATIONS)
            }
        }
        if (access == Access.BLOCKED) {
            PlatformButton("Open app settings", fill) { openAppSettings(activity, view) }
        }
    }
}

/** Granted or denied, never blocked: Android tells blocked only in a request's answer. */
private fun notificationAccess(activity: Activity): Access {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return Access.GRANTED
    val granted = activity.checkSelfPermission(NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
    return if (granted) Access.GRANTED else Access.DENIED
}

private const val NOTIFICATIONS = Manifest.permission.POST_NOTIFICATIONS

/**
 * The Connectivity card: the default network's summary, read once when the page opens (no
 * callback fires in airplane mode) and then followed through a default network callback on the
 * main thread, unregistered when the page goes.
 */
@Composable
private fun PlatformConnectivityCard() {
    val activity = LocalActivity.current ?: return
    var state by remember { mutableStateOf(PlatformModel.NO_NETWORK) }
    DisposableEffect(activity) {
        val manager = activity.getSystemService(ConnectivityManager::class.java)
        val reports = NetworkReports<Network>()
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                state = reports.capabilitiesChanged(network, summaryOf(caps))
            }

            override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
                reports.blockedChanged(network, blocked)?.let { state = it }
            }

            override fun onLost(network: Network) {
                reports.lost(network)?.let { state = it }
            }
        }
        if (manager != null) {
            state = manager.getNetworkCapabilities(manager.activeNetwork)
                ?.let(::summaryOf) ?: PlatformModel.NO_NETWORK
            manager.registerDefaultNetworkCallback(callback, Handler(Looper.getMainLooper()))
        }
        onDispose { manager?.unregisterNetworkCallback(callback) }
    }
    AppCard {
        CardHeader("Connectivity", "live")
        PlatformLine(PlatformModel.connectivityLine(state))
    }
}

private fun summaryOf(caps: NetworkCapabilities): NetworkSummary = PlatformModel.summary(
    PlatformModel.READ_CAPABILITIES.filter(caps::hasCapability).toSet(),
    PlatformModel.READ_TRANSPORTS.filter(caps::hasTransport).toSet(),
)

/** What the File card shows: a status line, then the file's lines once read. */
private sealed class FileLines {
    data class Status(val line: String) : FileLines()

    data class Read(val name: String, val type: String, val size: Long, val sum: Int) :
        FileLines()
}

/**
 * The File card: "Pick" opens the system document picker (`OpenDocument`, any type, no
 * persistable grant), then a `ContentResolver` read on a thread of its own shows the name, the
 * type, the size and [PlatformModel.addToSum]'s sum. A file past
 * [PlatformModel.MAX_PICKED_FILE_BYTES] reads "File too large", as the file picker refuses it.
 */
@Composable
private fun PlatformFileCard(fill: Color) {
    val activity = LocalActivity.current ?: return
    var lines by remember { mutableStateOf<FileLines>(FileLines.Status(NO_FILE)) }
    val reads = remember { NewestCall() }
    val open = remember { AtomicBoolean(true) }
    DisposableEffect(Unit) { onDispose { open.set(false) } }
    val launcher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri == null) {
            lines = FileLines.Status(NO_FILE)
            return@rememberLauncherForActivityResult
        }
        lines = FileLines.Status("Reading…")
        val number = reads.start()
        val main = Handler(Looper.getMainLooper())
        Thread({
            val result = readPicked(activity.applicationContext.contentResolver, uri)
            main.post { if (open.get() && reads.isNewest(number)) lines = result }
        }, FILE_THREAD).start()
    }
    AppCard {
        CardHeader("File", "document picker")
        PlatformButton("Pick", fill) { launcher.launch(arrayOf("*/*")) }
        when (val shown = lines) {
            is FileLines.Status -> PlatformLine(shown.line)
            is FileLines.Read -> {
                PlatformLine("Name: ${shown.name}")
                PlatformLine("Type: ${shown.type}")
                PlatformLine("Size: ${shown.size} bytes")
                PlatformLine(PlatformModel.sumLine(shown.sum))
            }
        }
    }
}

/**
 * Reads the picked document [uri] through [resolver] (the application's, so the read thread
 * holds no activity): its display name and type, each optional as the file picker treats them,
 * the size the provider reports checked against the cap before any read, then the bytes through
 * one reused buffer, each chunk zero-filled once summed and the whole buffer on every end. No
 * exception's message goes anywhere.
 */
private fun readPicked(resolver: ContentResolver, uri: Uri): FileLines {
    val name = PlatformModel.fileName(displayName(resolver, uri))
    val type = PlatformModel.fileType(providerType(resolver, uri))
    val buffer = ByteArray(READ_BUFFER_BYTES)
    return try {
        val descriptor = resolver.openFileDescriptor(uri, "r")
            ?: return FileLines.Status(UNREADABLE)
        descriptor.use {
            if (it.statSize > PlatformModel.MAX_PICKED_FILE_BYTES) {
                return FileLines.Status(TOO_LARGE)
            }
            FileInputStream(it.fileDescriptor).use { stream ->
                var size = 0L
                var sum = 0
                while (true) {
                    val count = stream.read(buffer)
                    if (count < 0) break
                    size += count
                    if (size > PlatformModel.MAX_PICKED_FILE_BYTES) {
                        return FileLines.Status(TOO_LARGE)
                    }
                    sum = PlatformModel.addToSum(sum, buffer, count)
                    buffer.fill(0, 0, count)
                }
                FileLines.Read(name, type, size, sum)
            }
        }
    } catch (_: Exception) {
        // IOException, SecurityException, IllegalArgumentException and the provider's own: any
        // failure of another app's provider reads as unreadable, as the file picker answers.
        FileLines.Status(UNREADABLE)
    } finally {
        buffer.fill(0)
    }
}

/** The document's display name, or null when the provider gives none or cannot answer. */
private fun displayName(resolver: ContentResolver, uri: Uri): String? = try {
    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        val column = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
        if (column >= 0 && cursor.moveToFirst() && !cursor.isNull(column)) {
            cursor.getString(column)
        } else {
            null
        }
    }
} catch (_: RuntimeException) {
    // A provider that cannot answer the query: the name is optional, the file is not.
    null
}

/** The provider's type, or null when it gives none or cannot answer. */
private fun providerType(resolver: ContentResolver, uri: Uri): String? = try {
    resolver.getType(uri)
} catch (_: RuntimeException) {
    // As for the name: the card then shows application/octet-stream.
    null
}

private const val NO_FILE = "No file picked"
private const val TOO_LARGE = "File too large"
private const val UNREADABLE = "File unreadable"
private const val FILE_THREAD = "twin-file"

/** The read's one buffer, zero-filled once summed. */
private const val READ_BUFFER_BYTES = 65_536
