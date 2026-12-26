package dev.framebind.composetwin

import java.util.concurrent.atomic.AtomicReference
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

/**
 * The plain parts of the Images page, the twin of the gallery's Images page
 * (`crates/framebind-gallery/src/images/`): the same 36 photos in the same order with the same
 * labels, the cards' texts, the image cache's bounds, the decode size rule of the Android decoder
 * and the `images=` statistics line of the gallery's host. `ImagesModelTest` reads each from the
 * gallery's and the framework's sources. Plain Kotlin, so the JVM tests can read it.
 */
object ImagesModel {
    /** One photo: its file in [FOLDER] and what it shows. */
    class Photo(val file: String, val label: String)

    /** One layer of an illustration: a Lucide icon's name and its paths on a 24 unit box. */
    class Layer(val name: String, val paths: List<String>, val primary: Boolean)

    /** An illustration: icon layers stacked, the first in the muted icon colour. */
    class Illustration(val label: String, val layers: List<Layer>)

    /** The photos' folder in the app's assets, the gallery's `FOLDER`. */
    const val FOLDER = "images"

    /** How many thumbnails a row holds, the gallery's `PER_ROW`. */
    const val PER_ROW = 3

    /** The hero's label, which `compare.sh` looks for, the gallery's `HERO_LABEL`. */
    const val HERO_LABEL = "Mountain by a lake"

    /** The photo with soft transparent edges, the gallery's `PUPPY_LABEL`. */
    const val PUPPY_LABEL = "Jack Russell puppy"

    /** The page's title. */
    const val TITLE = "Images"

    /** The hero's and the network picture's width over height, the gallery's `HERO_RATIO`. */
    const val HERO_RATIO = 16f / 9f

    /** The photos in the order the thumbnails show them, the gallery's `PHOTOS`. */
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

    /**
     * The "In the library" card's two pictures, which the gallery bundles in its library: the
     * twin reads the same files from its assets.
     */
    val BUNDLED = listOf(
        "majorca-sunset.jpg" to "Majorca at sunset, from above",
        "carnival-mask.png" to "Carnival mask",
    )

    /** The avatars: initials and the photo each shows, the gallery's `AVATARS`. */
    val AVATARS = listOf(
        "MP" to "Macaw parrot",
        "HS" to "Head of a stallion",
        "MD" to "Mallard duck",
    )

    /** The illustrations' side, in dp, the gallery's `ILLUSTRATION_DP`. */
    const val ILLUSTRATION_DP = 64.0f

    /** The illustrations, layer by layer, with the gallery's icons' paths (`icons/mod.rs`). */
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

    /** The photos the canvas draws side by side, the gallery's `CANVAS_PHOTOS`. */
    val CANVAS_PHOTOS = listOf("Canyon", "Ocean waves", "Forest")

    /** The canvas's label, the gallery's `CANVAS_LABEL`. */
    const val CANVAS_LABEL = "Canyon, ocean waves and forest, drawn on a canvas"

    /** The canvas's height, in dp, the gallery's `CANVAS_DP`. */
    const val CANVAS_DP = 120.0f

    /** The network card's picture on the measure server, the gallery's `NETWORK_PATH`. */
    const val NETWORK_PATH = "/images/mountain-lake.heic"

    /** The network picture's label, the gallery's `NETWORK_LABEL`. */
    const val NETWORK_LABEL = "Mountain by a lake, over the network"

    /** The network card's line in a build with no measure server: nothing is sent. */
    const val NO_HOST = "No picture host: nothing is sent"

    /** The state words of a picture, the gallery's `state_word`. */
    const val LOADING = "loading"
    const val SHOWN = "shown"
    const val COULD_NOT_LOAD = "refused (could not load)"

    /** The most decoded pixel bytes the cache holds, the image cache's `MAX_IMAGE_CACHE_BYTES`. */
    const val MAX_IMAGE_CACHE_BYTES = 32 shl 20

    /** The most bytes of one decoded picture, the image cache's `MAX_DECODED_IMAGE_BYTES`. */
    const val MAX_DECODED_IMAGE_BYTES = 16 shl 20

    /** The most encoded bytes of one picture, the image cache's `MAX_ENCODED_IMAGE_BYTES`. */
    const val MAX_ENCODED_IMAGE_BYTES = 32 shl 20

    /** The bytes of one RGBA pixel. */
    const val BYTES_PER_PIXEL = 4

    private const val MAX_DECODED_PIXELS = (MAX_DECODED_IMAGE_BYTES / BYTES_PER_PIXEL).toLong()

    /** The step a drawn side is rounded up to, the image cache's `IMAGE_SIZE_STEP_PX`. */
    const val IMAGE_SIZE_STEP_PX = 64

    /** The longest side asked of the decoder, the image cache's `MAX_IMAGE_SIDE_PX`. */
    const val MAX_IMAGE_SIDE_PX = 4_096

    /** The decodes waiting for a thread at most, the image cache's `MAX_PENDING_IMAGES`. */
    const val MAX_PENDING_IMAGES = 64

    /** The decode threads, the image cache's `MAX_IMAGE_DECODE_THREADS`. */
    const val MAX_IMAGE_DECODE_THREADS = 2

    /** How many recent decode times the percentiles read, the cache's `DECODE_TIMES`. */
    const val DECODE_TIMES = 64

    /** The asset path of [file]. */
    fun path(file: String) = "$FOLDER/$file"

    /** The network picture's URL on [host]. */
    fun url(host: String) = "https://$host$NETWORK_PATH"

    /** The network card's state line. */
    fun pictureLine(state: String) = "Picture: $state"

    /**
     * The side asked of the decoder for a side drawn [px] wide: rounded up to
     * [IMAGE_SIZE_STEP_PX] within 1 to [MAX_IMAGE_SIDE_PX]; a side that is not finite or not
     * positive asks for 1, as the image cache's `ask_for`.
     */
    fun askSide(px: Float): Int {
        if (!(px.isFinite() && px > 0f)) return 1
        val side = ceil(px).coerceAtMost(MAX_IMAGE_SIDE_PX.toFloat()).toInt()
        return (side + IMAGE_SIZE_STEP_PX - 1) / IMAGE_SIZE_STEP_PX * IMAGE_SIZE_STEP_PX
    }

    /**
     * The size a [width] by [height] picture decodes at for [ask], as in the gallery: under
     * `Cover` the ask first grows to cover its box (the image cache's `covering`), then the
     * decoder takes the largest size with the picture's aspect that fits the ask, the picture's
     * own sides and [MAX_DECODED_IMAGE_BYTES] (the Android decoder's `Plan::new`).
     */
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

    /**
     * The box that covers [ask]'s with a [width] by [height] picture: the picture scaled by the
     * larger of the two side ratios, never up, each side rounded up, then both scaled down
     * together to fit [MAX_IMAGE_SIDE_PX] and [MAX_DECODED_IMAGE_BYTES].
     */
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

/**
 * The box a picture is drawn in, in px rounded up ([ImagesModel.askSide]), and whether the picture
 * covers it.
 */
data class PictureAsk(val width: Int, val height: Int, val cover: Boolean) {
    /** The larger of two asks side by side, covering when either does. */
    fun wider(other: PictureAsk) = PictureAsk(
        max(width, other.width),
        max(height, other.height),
        cover || other.cover,
    )
}

/**
 * The pictures asked for and not yet there, one job for each source, by the gallery's image
 * cache's rule: every view of a source shares its one decode; a second size makes a decode still
 * waiting larger, and changes nothing once it runs or has ended. A source that failed stays
 * failed. Main thread only, but for [Job.start].
 */
class PictureRequests<B : Any> {
    /** One source's decode. */
    class Job<B : Any> internal constructor(first: PictureAsk) {
        private val ask = AtomicReference(first)
        @Volatile private var started: PictureAsk? = null
        internal val waiting = mutableListOf<(B?) -> Unit>()

        internal fun widen(other: PictureAsk) {
            ask.updateAndGet { it.wider(other) }
        }

        /** The ask to decode at, fixed at the first call. The pool thread calls it. */
        fun start(): PictureAsk = started ?: ask.get().also { started = it }
    }

    private val jobs = HashMap<String, Job<B>>()
    private val failed = HashSet<String>()

    /**
     * Adds [done] to the decode of [key] and gives a new job to run, or null when one is already
     * on its way, or when the source failed before (then [done] gets null at once).
     */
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

    /** Ends the decode of [key] with [picture], null when it failed. */
    fun finish(key: String, picture: B?) {
        if (picture == null) failed += key
        jobs.remove(key)?.waiting?.forEach { it(picture) }
    }

    /** Ends the decode of [key] unrun, as a full queue does: it may be asked for again. */
    fun refuse(key: String) {
        jobs.remove(key)?.waiting?.forEach { it(null) }
    }

    fun hasFailed(key: String) = key in failed
}

/**
 * The image cache's statistics for the `images=` line, as the gallery's image cache keeps them:
 * the decodes that ended with a picture, the nearest-rank p50 and p95 of the last
 * [ImagesModel.DECODE_TIMES] decode times in µs, and the evictions. Main thread only.
 */
class ImageStats {
    private var decodes = 0L
    private var evictions = 0L
    private val times = LongArray(ImagesModel.DECODE_TIMES)
    private var next = 0
    private var filled = 0

    /** Counts one decode of [us] µs. */
    fun decoded(us: Long) {
        decodes += 1
        times[next] = us
        next = (next + 1) % times.size
        filled = (filled + 1).coerceAtMost(times.size)
    }

    /** Counts one picture evicted at the cache's bound. */
    fun evicted() {
        evictions += 1
    }

    /**
     * The host's line, `images=<decodes> decode_p50_us=<n> decode_p95_us=<n> bytes_held=<n>
     * evictions=<n>`, with [bytesHeld] from the cache; null before any decode or eviction, as the
     * host prints none then.
     */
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
