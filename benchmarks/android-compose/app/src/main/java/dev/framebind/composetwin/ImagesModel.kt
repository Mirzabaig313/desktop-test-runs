package dev.framebind.composetwin

import java.util.concurrent.atomic.AtomicReference
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

object ImagesModel {
    class Photo(val file: String, val label: String)

    class Layer(val name: String, val paths: List<String>, val primary: Boolean)

    class Illustration(val label: String, val layers: List<Layer>)

    const val FOLDER = "images"

    const val PER_ROW = 3

    const val HERO_LABEL = "Mountain by a lake"

    const val PUPPY_LABEL = "Jack Russell puppy"

    const val TITLE = "Images"

    const val HERO_RATIO = 16f / 9f

    val PHOTOS: List<Photo> = listOf(
        Photo("antique-clock.webp", "Antique clock"),
        Photo("moselle-bridge.webp", "Bridge over the Moselle at Güls, about 1879"),
        Photo("carnival-mask.png", "Carnival mask"),
        Photo("university-at-dusk.webp", "University campus at dusk"),
        Photo("macarons.jpg", "Macarons in a box"),
        Photo("macaw.jpg", "Macaw parrot"),
        Photo("espresso.jpg", "Espresso pouring from a machine"),
        Photo("machu-picchu.heic", "Machu Picchu in mist"),
        Photo("blossom-twig.jpg", "Blossom on a twig"),
        Photo("mailbox.png", "Mailbox"),
        Photo("car-headlight.jpg", "Headlight of a vintage car"),
        Photo("rotary-phone.png", "Rotary phone"),
        Photo("leaf.jpg", "Leaf, close up"),
        Photo("jellyfish.jpg", "Jellyfish"),
        Photo("dragonfly.jpg", "Yellow dragonfly"),
        Photo("sanctuary-flowers.jpg", "Flowers in a sanctuary garden"),
        Photo("madeira-rooftop.jpg", "Rooftop on Madeira at sunset"),
        Photo("madrid-facade.jpg", "Building facade in Madrid"),
        Photo("forest.jpg", "Forest"),
        Photo("bouquet.jpg", "Bouquet from above"),
        Photo("canyon.heic", "Canyon"),
        Photo("magnolia.jpg", "Magnolia blossom"),
        Photo("ocean-waves.jpg", "Ocean waves"),
        Photo("mailboxes.jpg", "Row of numbered mailboxes"),
        Photo("mountain-lake.heic", HERO_LABEL),
        Photo("stallion.jpg", "Head of a stallion"),
        Photo("tree-bark.jpg", "Tree bark"),
        Photo("majorca-sunset.jpg", "Majorca at sunset, from above"),
        Photo("waffles.jpg", "Waffles"),
        Photo("pasta.jpg", "Making pasta"),
        Photo("maldives.heic", "Tropical island in the Maldives"),
        Photo("mallard.jpg", "Mallard duck"),
        Photo("pizza.png", "Pizza quattro stagioni"),
        Photo("blue-flowers.png", "Blue flowers"),
        Photo("puerto-madero.webp", "Puerto Madero, Buenos Aires"),
        Photo("puppy.png", PUPPY_LABEL),
    )

    val BUNDLED = listOf(
        "majorca-sunset.jpg" to "Majorca at sunset, from above",
        "carnival-mask.png" to "Carnival mask",
    )

    val AVATARS = listOf(
        "MP" to "Macaw parrot",
        "HS" to "Head of a stallion",
        "MD" to "Mallard duck",
    )

    const val ILLUSTRATION_DP = 64.0f

    val ILLUSTRATIONS = listOf(
        Illustration(
            "A folder with a star",
            listOf(
                Layer(
                    "folder",
                    listOf(
                        "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9" +
                            "L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z",
                    ),
                    primary = false,
                ),
                Layer("star", Lucide.STAR.paths, primary = true),
            ),
        ),
        Illustration(
            "A lock and its key",
            listOf(
                Layer(
                    "lock",
                    listOf(
                        "M5 11H19A2 2 0 0 1 21 13V20A2 2 0 0 1 19 22H5A2 2 0 0 1 3 20V13" +
                            "A2 2 0 0 1 5 11Z",
                        "M7 11V7a5 5 0 0 1 10 0v4",
                    ),
                    primary = false,
                ),
                Layer(
                    "key-round",
                    listOf(
                        "M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 " +
                            "1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 " +
                            "0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z",
                        "M16 7.5A0.5 0.5 0 0 1 17 7.5A0.5 0.5 0 0 1 16 7.5Z",
                    ),
                    primary = true,
                ),
            ),
        ),
        Illustration(
            "Sun and moon",
            listOf(
                Layer(
                    "sun",
                    listOf(
                        "M8 12A4 4 0 0 1 16 12A4 4 0 0 1 8 12Z",
                        "M12 2v2",
                        "M12 20v2",
                        "m4.93 4.93 1.41 1.41",
                        "m17.66 17.66 1.41 1.41",
                        "M2 12h2",
                        "M20 12h2",
                        "m6.34 17.66-1.41 1.41",
                        "m19.07 4.93-1.41 1.41",
                    ),
                    primary = false,
                ),
                Layer(
                    "moon",
                    listOf(
                        "M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803" +
                            "a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401",
                    ),
                    primary = true,
                ),
            ),
        ),
    )

    val CANVAS_PHOTOS = listOf("Canyon", "Ocean waves", "Forest")

    const val CANVAS_LABEL = "Canyon, ocean waves and forest, drawn on a canvas"

    const val CANVAS_DP = 120.0f

    const val NETWORK_PATH = "/images/mountain-lake.heic"

    const val NETWORK_LABEL = "Mountain by a lake, over the network"

    const val NO_HOST = "No picture host: nothing is sent"

    const val LOADING = "loading"
    const val SHOWN = "shown"
    const val COULD_NOT_LOAD = "refused (could not load)"

    const val MAX_IMAGE_CACHE_BYTES = 32 shl 20

    const val MAX_DECODED_IMAGE_BYTES = 16 shl 20

    const val MAX_ENCODED_IMAGE_BYTES = 32 shl 20

    const val BYTES_PER_PIXEL = 4

    private const val MAX_DECODED_PIXELS = (MAX_DECODED_IMAGE_BYTES / BYTES_PER_PIXEL).toLong()

    const val IMAGE_SIZE_STEP_PX = 64

    const val MAX_IMAGE_SIDE_PX = 4_096

    const val MAX_PENDING_IMAGES = 64

    const val MAX_IMAGE_DECODE_THREADS = 2

    const val DECODE_TIMES = 64

    fun path(file: String) = "$FOLDER/$file"

    fun url(host: String) = "https://$host$NETWORK_PATH"

    fun pictureLine(state: String) = "Picture: $state"

    fun askSide(px: Float): Int {
        if (!(px.isFinite() && px > 0f)) return 1
        val side = ceil(px).coerceAtMost(MAX_IMAGE_SIDE_PX.toFloat()).toInt()
        return (side + IMAGE_SIZE_STEP_PX - 1) / IMAGE_SIZE_STEP_PX * IMAGE_SIZE_STEP_PX
    }

    fun decodeSize(width: Int, height: Int, ask: PictureAsk): Pair<Int, Int> {
        val (askWidth, askHeight) =
            if (ask.cover) covering(width, height, ask) else ask.width to ask.height
        val wide = width.toLong() * askHeight >= height.toLong() * askWidth
        val (w, h) = when {
            width <= askWidth && height <= askHeight -> width to height
            wide -> askWidth to scaled(height, askWidth, width)
            else -> scaled(width, askHeight, height) to askHeight
        }
        val pixels = w.toLong() * h
        if (pixels <= MAX_DECODED_PIXELS) return w to h
        val side = sqrt((MAX_DECODED_PIXELS * w / h).toDouble())
        val narrowed = side.toLong().coerceAtLeast(1)
        return narrowed.toInt() to (narrowed * h / w).coerceAtLeast(1).toInt()
    }

    private fun covering(width: Int, height: Int, ask: PictureAsk): Pair<Int, Int> {
        val scale = max(ask.width.toDouble() / width, ask.height.toDouble() / height)
            .coerceAtMost(1.0)
        val w = ceil(width * scale)
        val h = ceil(height * scale)
        val sideFit = MAX_IMAGE_SIDE_PX / max(w, h)
        val bytesFit = sqrt(MAX_DECODED_IMAGE_BYTES / (w * h * BYTES_PER_PIXEL))
        val fit = min(sideFit, bytesFit)
        if (fit >= 1.0) return w.toInt() to h.toInt()
        return floor(w * fit).toInt().coerceAtLeast(1) to floor(h * fit).toInt().coerceAtLeast(1)
    }

    private fun scaled(side: Int, to: Int, from: Int): Int =
        ((side.toLong() * to + from / 2) / from).coerceAtLeast(1).toInt()
}

data class PictureAsk(val width: Int, val height: Int, val cover: Boolean) {
    fun wider(other: PictureAsk) = PictureAsk(
        max(width, other.width),
        max(height, other.height),
        cover || other.cover,
    )
}

class PictureRequests<B : Any> {
    class Job<B : Any> internal constructor(first: PictureAsk) {
        private val ask = AtomicReference(first)
        @Volatile private var started: PictureAsk? = null
        internal val waiting = mutableListOf<(B?) -> Unit>()

        internal fun widen(other: PictureAsk) {
            ask.updateAndGet { it.wider(other) }
        }

        fun start(): PictureAsk = started ?: ask.get().also { started = it }
    }

    private val jobs = HashMap<String, Job<B>>()
    private val failed = HashSet<String>()

    fun join(key: String, ask: PictureAsk, done: (B?) -> Unit): Job<B>? {
        if (key in failed) {
            done(null)
            return null
        }
        val running = jobs[key]
        val job = running ?: Job<B>(ask).also { jobs[key] = it }
        job.widen(ask)
        job.waiting += done
        return if (running == null) job else null
    }

    fun finish(key: String, picture: B?) {
        if (picture == null) failed += key
        jobs.remove(key)?.waiting?.forEach { it(picture) }
    }

    fun refuse(key: String) {
        jobs.remove(key)?.waiting?.forEach { it(null) }
    }

    fun hasFailed(key: String) = key in failed
}

class ImageStats {
    private var decodes = 0L
    private var evictions = 0L
    private val times = LongArray(ImagesModel.DECODE_TIMES)
    private var next = 0
    private var filled = 0

    fun decoded(us: Long) {
        decodes += 1
        times[next] = us
        next = (next + 1) % times.size
        filled = (filled + 1).coerceAtMost(times.size)
    }

    fun evicted() {
        evictions += 1
    }

    fun line(bytesHeld: Int): String? {
        if (decodes == 0L && evictions == 0L && bytesHeld == 0) return null
        val sorted = times.copyOf(filled).also { it.sort() }
        return "images=$decodes decode_p50_us=${percentile(sorted, 50)} " +
            "decode_p95_us=${percentile(sorted, 95)} bytes_held=$bytesHeld evictions=$evictions"
    }

    private fun percentile(sorted: LongArray, p: Int): Long {
        if (sorted.isEmpty()) return 0
        val rank = ((sorted.size * p + 99) / 100).coerceAtLeast(1)
        return sorted[rank - 1]
    }
}
