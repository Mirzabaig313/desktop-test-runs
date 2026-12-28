package dev.framebind.composetwin

import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Context
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.io.IOException
import java.io.InputStream
import java.net.URL
import java.nio.ByteBuffer
import javax.net.ssl.HttpsURLConnection
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The gallery's Images page. */
@Composable
fun ImagesScreen() {
    val context = LocalContext.current
    val loader = remember { ImagesLoader() }
    DisposableEffect(loader) { onDispose { loader.close() } }
    val pictures = remember(loader, context) { Pictures(loader, context) }
    val rows = (ImagesModel.PHOTOS.size + ImagesModel.PER_ROW - 1) / ImagesModel.PER_ROW
    Column(Modifier.fillMaxSize()) {
        Text(
            ImagesModel.TITLE,
            modifier = Modifier.padding(
                horizontal = Tokens.space.l.dp,
                vertical = Tokens.space.s.dp,
            ),
            style = MaterialTheme.typography.headlineMedium,
        )
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            item(key = "hero") { Part { Hero(pictures) } }
            items(rows, key = { "row$it" }) { Part { ThumbnailRow(it, pictures) } }
            item(key = "bundled") { Part { BundledCard(pictures) } }
            item(key = "edges") { Part { TransparentEdgesCard(pictures) } }
            item(key = "avatars") { Part { AvatarsCard(pictures) } }
            item(key = "illustrations") { Part { IllustrationsCard() } }
            item(key = "canvas") { Part { CanvasCard(pictures) } }
            item(key = "network") { Part { NetworkCard(pictures) } }
            item(key = "capture") { Part { CaptureCard(pictures) } }
        }
    }
}

@Composable
private fun Part(content: @Composable () -> Unit) {
    Box(Modifier.padding(horizontal = Tokens.space.l.dp, vertical = Tokens.space.xs.dp)) {
        content()
    }
}

private class Pictures(val loader: ImagesLoader, val context: Context) {
    fun asset(file: String): PictureSource = file("asset:$file", file)

    fun bundled(file: String): PictureSource = file("library:$file", file)

    fun photo(label: String): PictureSource =
        asset(ImagesModel.PHOTOS.first { it.label == label }.file)

    fun content(uri: Uri): PictureSource = PictureSource("content:$uri") {
        ImageDecoder.createSource(context.contentResolver, uri)
    }

    private fun file(key: String, file: String) = PictureSource(key) {
        val bytes = context.assets.open(ImagesModel.path(file)).use {
            readExactly(it, it.available().toLong())
        }
        ImageDecoder.createSource(ByteBuffer.wrap(bytes))
    }
}

private fun readExactly(stream: InputStream, length: Long): ByteArray {
    if (length !in 0..ImagesModel.MAX_ENCODED_IMAGE_BYTES) throw IOException("length")
    val bytes = ByteArray(length.toInt())
    var filled = 0
    while (filled < bytes.size) {
        val n = stream.read(bytes, filled, bytes.size - filled)
        if (n < 0) {
            bytes.fill(0)
            throw IOException("short")
        }
        filled += n
    }
    return bytes
}

private fun Modifier.onMeasured(measured: (IntSize) -> Unit): Modifier =
    layout { measurable, constraints ->
        val placeable = measurable.measure(constraints)
        measured(IntSize(placeable.width, placeable.height))
        layout(placeable.width, placeable.height) { placeable.place(0, 0) }
    }

private fun askFor(width: Float, height: Float, cover: Boolean) =
    PictureAsk(ImagesModel.askSide(width), ImagesModel.askSide(height), cover)

@Composable
private fun Picture(
    loader: ImagesLoader,
    source: PictureSource,
    label: String,
    modifier: Modifier,
    shape: Shape = RectangleShape,
    scale: ContentScale = ContentScale.Crop,
    onState: (String) -> Unit = {},
) = key(source.key) {
    var bitmap by remember { mutableStateOf(loader.cached(source.key)) }
    val shown = bitmap
    if (shown != null) {
        Image(shown, label, modifier.clip(shape), contentScale = scale)
    } else {
        val asked = remember { arrayOf(IntSize.Zero) }
        Spacer(
            modifier
                .semantics {
                    contentDescription = label
                    role = Role.Image
                }
                .onMeasured { size ->
                    if (size.width > 0 && size.height > 0 && size != asked[0]) {
                        asked[0] = size
                        val cover = scale == ContentScale.Crop
                        val ask = askFor(size.width.toFloat(), size.height.toFloat(), cover)
                        loader.request(source, ask) {
                            bitmap = it
                            onState(
                                if (it == null) ImagesModel.COULD_NOT_LOAD else ImagesModel.SHOWN,
                            )
                        }
                    }
                },
        )
    }
}

@Composable
private fun Hero(pictures: Pictures) {
    Picture(
        pictures.loader,
        pictures.photo(ImagesModel.HERO_LABEL),
        ImagesModel.HERO_LABEL,
        Modifier.fillMaxWidth().aspectRatio(ImagesModel.HERO_RATIO),
        RoundedCornerShape(Tokens.radius.l.dp),
    )
}

@Composable
private fun ThumbnailRow(row: Int, pictures: Pictures) {
    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp)) {
        for (i in row * ImagesModel.PER_ROW until (row + 1) * ImagesModel.PER_ROW) {
            val photo = ImagesModel.PHOTOS.getOrNull(i)
            val cell = Modifier.weight(1f).aspectRatio(1f)
            if (photo == null) {
                Box(cell)
            } else {
                Picture(
                    pictures.loader,
                    pictures.asset(photo.file),
                    photo.label,
                    cell,
                    RoundedCornerShape(Tokens.radius.s.dp),
                )
            }
        }
    }
}

@Composable
private fun BundledCard(pictures: Pictures) {
    AppCard {
        CardHeader("In the library", "2 pictures")
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp)) {
            for ((file, label) in ImagesModel.BUNDLED) {
                Picture(
                    pictures.loader,
                    pictures.bundled(file),
                    label,
                    Modifier.weight(1f).aspectRatio(1f),
                    RoundedCornerShape(Tokens.radius.m.dp),
                )
            }
        }
    }
}

@Composable
private fun TransparentEdgesCard(pictures: Pictures) {
    val c = AppTheme.colors
    AppCard {
        CardHeader("Transparent edges", "over colour")
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp)) {
            for (fill in listOf(c.primaryFill, c.surfacePressed)) {
                Box(
                    Modifier
                        .weight(1f)
                        .aspectRatio(1f)
                        .clip(RoundedCornerShape(Tokens.radius.m.dp))
                        .background(fill)
                        .padding(Tokens.space.s.dp),
                ) {
                    Picture(
                        pictures.loader,
                        pictures.photo(ImagesModel.PUPPY_LABEL),
                        ImagesModel.PUPPY_LABEL,
                        Modifier.fillMaxSize(),
                        scale = ContentScale.Fit,
                    )
                }
            }
        }
    }
}

@Composable
private fun AvatarsCard(pictures: Pictures) {
    val c = AppTheme.colors
    AppCard {
        CardHeader("Avatars", "photos in circles")
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.m.dp)) {
            for ((initials, label) in ImagesModel.AVATARS) {
                Box(
                    Modifier.size(AVATAR_DP.dp).clip(CircleShape).background(c.tonalFill),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(initials, style = MaterialTheme.typography.labelLarge, color = c.primary)
                    val source = pictures.photo(label)
                    Picture(pictures.loader, source, label, Modifier.fillMaxSize(), CircleShape)
                }
            }
        }
    }
}

@Composable
private fun IllustrationsCard() {
    val c = AppTheme.colors
    AppCard {
        CardHeader("Illustrations", "icons in layers")
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.space.l.dp)) {
            for (illustration in ImagesModel.ILLUSTRATIONS) {
                val paths = remember(illustration) {
                    illustration.layers.map { layer ->
                        layer.primary to
                            layer.paths.map { PathParser().parsePathString(it).toPath() }
                    }
                }
                val folder = illustration.layers.first().name == "folder"
                val muted = if (folder) c.icon else c.onSurfaceMuted
                Canvas(
                    Modifier
                        .size(ImagesModel.ILLUSTRATION_DP.dp)
                        .semantics {
                            contentDescription = illustration.label
                            role = Role.Image
                        },
                ) {
                    val unit = size.minDimension / Lucide.VIEWBOX
                    scale(unit, unit, pivot = Offset.Zero) {
                        for ((primary, layer) in paths) {
                            for (path in layer) {
                                drawPath(
                                    path,
                                    if (primary) c.primary else muted,
                                    style = Stroke(
                                        width = Lucide.STROKE_WIDTH,
                                        cap = StrokeCap.Round,
                                        join = StrokeJoin.Round,
                                    ),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CanvasCard(pictures: Pictures) {
    val sources = remember { ImagesModel.CANVAS_PHOTOS.map(pictures::photo) }
    val bitmaps = remember { sources.map { mutableStateOf(pictures.loader.cached(it.key)) } }
    val asked = remember { arrayOf(IntSize.Zero) }
    val gapPx = with(LocalDensity.current) { Tokens.space.s.dp.toPx() }
    val sideOf = { width: Float -> (width - gapPx * (sources.size - 1)) / sources.size }
    AppCard {
        CardHeader("Canvas", "Painter::image")
        Canvas(
            Modifier
                .fillMaxWidth()
                .height(ImagesModel.CANVAS_DP.dp)
                .onMeasured { size ->
                    if (size == asked[0]) return@onMeasured
                    asked[0] = size
                    val ask = askFor(sideOf(size.width.toFloat()), size.height.toFloat(), true)
                    for ((source, bitmap) in sources.zip(bitmaps)) {
                        if (Snapshot.withoutReadObservation { bitmap.value } != null) continue
                        pictures.loader.request(source, ask) { bitmap.value = it }
                    }
                }
                .semantics {
                    contentDescription = ImagesModel.CANVAS_LABEL
                    role = Role.Image
                },
        ) {
            val side = sideOf(size.width)
            val radius = CornerRadius(Tokens.radius.m.dp.toPx())
            for ((i, bitmap) in bitmaps.withIndex()) {
                val photo = bitmap.value ?: continue
                val x = i * (side + gapPx)
                val clip = Path().apply {
                    addRoundRect(RoundRect(x, 0f, x + side, size.height, radius))
                }
                clipPath(clip) { drawCover(photo, x, side, size.height) }
            }
        }
    }
}

private fun DrawScope.drawCover(
    bitmap: ImageBitmap,
    x: Float,
    w: Float,
    h: Float,
) {
    val scale = maxOf(w / bitmap.width, h / bitmap.height)
    val srcW = (w / scale).roundToInt().coerceIn(1, bitmap.width)
    val srcH = (h / scale).roundToInt().coerceIn(1, bitmap.height)
    drawImage(
        bitmap,
        srcOffset = IntOffset((bitmap.width - srcW) / 2, (bitmap.height - srcH) / 2),
        srcSize = IntSize(srcW, srcH),
        dstOffset = IntOffset(x.roundToInt(), 0),
        dstSize = IntSize(w.roundToInt(), h.roundToInt()),
    )
}

@Composable
private fun NetworkCard(pictures: Pictures) {
    val host = BuildConfig.LAB_HTTPS_HOST
    val source = remember { networkSource(host) }
    var state by remember { mutableStateOf(pictures.loader.state(source.key)) }
    AppCard {
        CardHeader("Network", host.ifEmpty { "no host" })
        if (host.isEmpty()) {
            Text(ImagesModel.NO_HOST, color = AppTheme.colors.onSurfaceMuted)
        } else {
            Picture(
                pictures.loader,
                source,
                ImagesModel.NETWORK_LABEL,
                Modifier.fillMaxWidth().aspectRatio(ImagesModel.HERO_RATIO),
                RoundedCornerShape(Tokens.radius.m.dp),
                onState = { state = it },
            )
            Text(ImagesModel.pictureLine(state))
        }
    }
}

private fun networkSource(host: String): PictureSource {
    var body = ByteArray(0)
    return PictureSource("network:${ImagesModel.NETWORK_PATH}", release = { body.fill(0) }) {
        body = fetch(ImagesModel.url(host))
        ImageDecoder.createSource(ByteBuffer.wrap(body))
    }
}

private fun fetch(url: String): ByteArray {
    val connection = URL(url).openConnection() as HttpsURLConnection
    connection.useCaches = false
    connection.instanceFollowRedirects = false
    connection.connectTimeout = CONNECT_TIMEOUT_MS
    connection.readTimeout = READ_TIMEOUT_MS
    try {
        if (connection.responseCode != HTTP_OK) throw IOException("status")
        return connection.inputStream.use { readExactly(it, connection.contentLengthLong) }
    } finally {
        connection.disconnect()
    }
}

@Composable
private fun CaptureCard(pictures: Pictures) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var line by rememberSaveable { mutableStateOf("Nothing picked yet") }
    var shown by rememberSaveable { mutableStateOf<Uri?>(null) }
    var target by rememberSaveable { mutableStateOf<Uri?>(null) }
    val drop = { target?.let { scope.launch { deleteItem(context, it) } }; target = null }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        line = if (uri == null) "Photo: cancelled" else "Photo: picked"
        if (uri != null) shown = uri
    }
    val photo = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        line = if (ok) "Photo: taken" else "Photo: cancelled"
        if (ok) shown = target else drop()
    }
    val video = rememberLauncherForActivityResult(ActivityResultContracts.CaptureVideo()) { ok ->
        line = if (ok) "Video: recorded" else "Video: cancelled"
        if (!ok) drop()
    }
    val capture = { what: String, isVideo: Boolean, camera: ActivityResultLauncher<Uri> ->
        scope.launch {
            val item = newItem(context, isVideo)
            target = item
            if (item == null) {
                line = "$what: no place to save"
            } else if (!camera.starts(item)) {
                line = "$what: no camera app"
                drop()
            }
        }
        Unit
    }
    AppCard {
        CardHeader("Photos and camera", "system apps")
        AppButton("Pick a photo", ButtonVariant.FILLED, {
            val photos = PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)
            if (!pick.starts(photos)) line = "Photo: no photo picker"
        })
        AppButton("Take a photo", ButtonVariant.TONAL, { capture("Photo", false, photo) })
        AppButton("Record a video", ButtonVariant.TONAL, { capture("Video", true, video) })
        Text(line)
        shown?.let {
            Picture(
                pictures.loader,
                pictures.content(it),
                "The photo picked or taken",
                Modifier.fillMaxWidth().aspectRatio(ImagesModel.HERO_RATIO),
                RoundedCornerShape(Tokens.radius.m.dp),
                scale = ContentScale.Fit,
            )
        }
    }
}

private fun <I> ActivityResultLauncher<I>.starts(input: I): Boolean = try {
    launch(input)
    true
} catch (e: ActivityNotFoundException) {
    false
}

private suspend fun deleteItem(context: Context, item: Uri) {
    withContext(Dispatchers.IO + NonCancellable) {
        context.contentResolver.delete(item, null, null)
    }
}

private suspend fun newItem(context: Context, video: Boolean): Uri? = withContext(Dispatchers.IO) {
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, "twin-${System.currentTimeMillis()}")
        put(MediaStore.MediaColumns.MIME_TYPE, if (video) "video/mp4" else "image/jpeg")
    }
    val collection = if (video) {
        MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    } else {
        MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    }
    context.contentResolver.insert(collection, values)
}

private const val AVATAR_DP = 40
private const val HTTP_OK = 200
private const val CONNECT_TIMEOUT_MS = 10_000
private const val READ_TIMEOUT_MS = 30_000
