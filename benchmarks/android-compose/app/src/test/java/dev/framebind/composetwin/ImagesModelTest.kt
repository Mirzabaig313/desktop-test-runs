package dev.framebind.composetwin

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Images page's plain parts against the gallery's Images page (`crates/framebind-gallery/
 * src/images/`), the image cache's bounds, statistics and rules (`framebind-core/src/image/`),
 * the decode sizes the cache's and the Android decoder's own tests expect (`cache/tests/jobs.rs`,
 * `framebind-android/src/image_decoder/tests.rs`: the same inputs, both apps) and the host's
 * `images=` line (`framebind-host/src/statistics/`).
 */
class ImagesModelTest {
    private val photos = FrameworkSource.read("crates/framebind-gallery/src/images/photos.rs")
    private val sources = FrameworkSource.read("crates/framebind-gallery/src/images/sources.rs")
    private val cards = FrameworkSource.read("crates/framebind-gallery/src/images/cards.rs")
    private val core = FrameworkSource.read("crates/framebind-core/src/image/mod.rs")
    private val cache = FrameworkSource.read("crates/framebind-core/src/image/cache/mod.rs")
    private val cacheTests =
        FrameworkSource.read("crates/framebind-core/src/image/cache/tests/jobs.rs")
    private val planTests =
        FrameworkSource.read("crates/framebind-android/src/image_decoder/tests.rs")
    private val page = FrameworkSource.read("crates/framebind-gallery/src/images/mod.rs")
    private val stats = FrameworkSource.read("crates/framebind-core/src/image/cache/stats.rs")
    private val host = FrameworkSource.read("crates/framebind-host/src/statistics/mod.rs")
    private val icons = FrameworkSource.read("crates/framebind-widgets/src/icons/mod.rs")

    /** The folder [path] (relative to the repository's root), found by walking up from the working folder. */
    private fun folder(path: String): File {
        var dir: File? = File("").absoluteFile
        while (dir != null) {
            val f = File(dir, path)
            if (f.isDirectory) return f
            dir = dir.parentFile
        }
        error("$path not found")
    }

    private fun rustString(source: String, name: String): String =
        Regex("""const $name: &str = "([^"]*)";""").find(source)?.groupValues?.get(1)
            ?: error("no const $name")

    @Test
    fun thePhotosAreTheGallerysInOrder() {
        val labels = mapOf(
            "HERO_LABEL" to rustString(photos, "HERO_LABEL"),
            "PUPPY_LABEL" to rustString(photos, "PUPPY_LABEL"),
        )
        val galleryPhotos = Regex("""photo\(\s*"([^"]+)",\s*(?:"([^"]+)"|(\w+)),?\s*\)""")
            .findAll(photos)
            .map { m ->
                m.groupValues[1] to m.groupValues[2].ifEmpty { labels.getValue(m.groupValues[3]) }
            }
            .toList()
        assertEquals(36, galleryPhotos.size)
        assertEquals(galleryPhotos, ImagesModel.PHOTOS.map { it.file to it.label })
        assertEquals(labels["HERO_LABEL"], ImagesModel.HERO_LABEL)
        assertEquals(labels["PUPPY_LABEL"], ImagesModel.PUPPY_LABEL)
        assertTrue(photos.contains("const PER_ROW: usize = ${ImagesModel.PER_ROW};"))
        assertEquals(rustString(photos, "FOLDER"), ImagesModel.FOLDER)
        assertEquals("images/leaf.jpg", ImagesModel.path("leaf.jpg"))
    }

    @Test
    fun everyPhotoIsInTheGallerysAssets() {
        // The twin's build takes its assets from this folder.
        val gallery = folder("android/gallery/src/main/assets/images")
        val names = gallery.listFiles()!!.map { it.name }.sorted()
        assertEquals(ImagesModel.PHOTOS.map { it.file }.sorted(), names - "SOURCES.txt")
    }

    @Test
    fun theCardsTextsAreTheGallerys() {
        assertEquals(rustString(page, "TITLE"), ImagesModel.TITLE)
        assertEquals(rustString(sources, "NO_HOST"), ImagesModel.NO_HOST)
        assertTrue(page.contains("const HERO_RATIO: f32 = 16.0 / 9.0;"))
        assertEquals(16f / 9f, ImagesModel.HERO_RATIO, 0f)
        assertEquals(rustString(sources, "NETWORK_PATH"), ImagesModel.NETWORK_PATH)
        assertEquals(rustString(sources, "NETWORK_LABEL"), ImagesModel.NETWORK_LABEL)
        assertEquals(rustString(sources, "CANVAS_LABEL"), ImagesModel.CANVAS_LABEL)
        for (label in ImagesModel.CANVAS_PHOTOS) assertTrue(label, sources.contains("\"$label\""))
        assertTrue(sources.contains("CANVAS_DP: f32 = ${ImagesModel.CANVAS_DP}"))
        for ((initials, label) in ImagesModel.AVATARS) {
            assertTrue(label, cards.contains("(\"$initials\", \"$label\")"))
            assertTrue(label, ImagesModel.PHOTOS.any { it.label == label })
        }
        for ((file, label) in ImagesModel.BUNDLED) {
            assertTrue(label, ImagesModel.PHOTOS.any { it.file == file && it.label == label })
        }
        assertTrue(cards.contains("images/majorca-sunset.jpg"))
        assertTrue(photos.contains("photo(\"carnival-mask.png\", \"Carnival mask\")"))
        assertTrue(cards.contains("ILLUSTRATION_DP: f32 = ${ImagesModel.ILLUSTRATION_DP}"))
        assertEquals(
            "https://localhost:8443/images/mountain-lake.heic",
            ImagesModel.url("localhost:8443"),
        )
    }

    @Test
    fun theIllustrationsAreTheGallerysLayers() {
        for (illustration in ImagesModel.ILLUSTRATIONS) {
            assertTrue(illustration.label, cards.contains(".label(\"${illustration.label}\")"))
            for (layer in illustration.layers) {
                val rustName = layer.name.uppercase().replace('-', '_')
                val start = icons.indexOf("pub const $rustName: IconData")
                assertTrue(layer.name, start >= 0)
                val text = icons.substring(start, icons.indexOf(");", start))
                val literals = Regex(""""([^"]*)"""")
                    .findAll(text).map { it.groupValues[1] }.toList()
                assertEquals(layer.name, literals.drop(1), layer.paths)
                assertTrue(layer.name, cards.contains("icons::$rustName"))
            }
        }
        assertEquals(listOf(2, 2, 2), ImagesModel.ILLUSTRATIONS.map { it.layers.size })
    }

    @Test
    fun theBoundsAreTheImageCaches() {
        assertTrue(core.contains("pub const MAX_IMAGE_CACHE_BYTES: usize = 32 << 20;"))
        assertEquals(32 shl 20, ImagesModel.MAX_IMAGE_CACHE_BYTES)
        val step = ImagesModel.IMAGE_SIZE_STEP_PX
        assertTrue(core.contains("pub const IMAGE_SIZE_STEP_PX: u32 = $step;"))
        assertTrue(core.contains("pub const MAX_IMAGE_SIDE_PX: u32 = 4_096;"))
        assertEquals(4_096, ImagesModel.MAX_IMAGE_SIDE_PX)
        assertTrue(core.contains("pub const MAX_DECODED_IMAGE_BYTES: usize = 16 << 20;"))
        assertEquals(16 shl 20, ImagesModel.MAX_DECODED_IMAGE_BYTES)
        assertTrue(core.contains("pub const MAX_ENCODED_IMAGE_BYTES: usize = 32 << 20;"))
        assertEquals(32 shl 20, ImagesModel.MAX_ENCODED_IMAGE_BYTES)
        val pending = ImagesModel.MAX_PENDING_IMAGES
        assertTrue(core.contains("pub const MAX_PENDING_IMAGES: usize = $pending;"))
        val threads = ImagesModel.MAX_IMAGE_DECODE_THREADS
        assertTrue(core.contains("pub const MAX_IMAGE_DECODE_THREADS: usize = $threads;"))
        assertTrue(stats.contains("const DECODE_TIMES: usize = ${ImagesModel.DECODE_TIMES};"))
    }

    @Test
    fun aDrawnSideIsRoundedUpToTheStep() {
        assertEquals(128, ImagesModel.askSide(100.2f))
        assertEquals(64, ImagesModel.askSide(64f))
        assertEquals(64, ImagesModel.askSide(0.5f))
        assertEquals(1, ImagesModel.askSide(0f))
        assertEquals(1, ImagesModel.askSide(-3f))
        assertEquals(1, ImagesModel.askSide(Float.NaN))
        assertEquals(4_096, ImagesModel.askSide(10_000f))
    }

    /** The int of a Rust literal such as `4_096`. */
    private fun int(literal: String) = literal.replace("_", "").toInt()

    @Test
    fun aCoverPictureDecodesAtTheGallerysSize() {
        // The cases of the image cache's own test of `covering`: the same inputs, its sizes.
        val cases = Regex(
            """covering\(header\(([\d_]+), ([\d_]+)\), DecodeAsk::new\(([\d_]+), ([\d_]+)\)\);""" +
                """[\s\S]*?assert_eq!\(\(ask\.max_width_px\(\), ask\.max_height_px\(\)\), """ +
                """\(([\d_]+), ([\d_]+)\)\);""",
        ).findAll(cacheTests).map { m -> m.groupValues.drop(1).map(::int) }.toList()
        assertEquals(4, cases.size)
        for ((w, h, askW, askH, toW, toH) in cases.map { Case(it) }) {
            val ask = PictureAsk(askW, askH, cover = true)
            assertEquals("$w x $h in $askW x $askH", toW to toH, ImagesModel.decodeSize(w, h, ask))
        }
        // A landscape photo in a square thumbnail: as tall as the box, wider than it.
        assertEquals(577 to 384, ImagesModel.decodeSize(640, 426, PictureAsk(384, 384, true)))
    }

    @Test
    fun aContainedPictureDecodesAtTheGallerysSize() {
        // The cases of the Android decoder's own tests of `Plan::new`.
        val cases = Regex(
            """assert_eq!\(target\(\(([\d_]+), ([\d_]+)\), \(([\d_]+), ([\d_]+)\)\), """ +
                """\(([\d_]+), ([\d_]+)\)\);""",
        ).findAll(planTests).map { m -> m.groupValues.drop(1).map(::int) }.toList()
        assertTrue("${cases.size} cases", cases.size >= 6)
        for ((w, h, askW, askH, toW, toH) in cases.map { Case(it) }) {
            val ask = PictureAsk(askW, askH, cover = false)
            assertEquals("$w x $h in $askW x $askH", toW to toH, ImagesModel.decodeSize(w, h, ask))
        }
        assertEquals(384 to 256, ImagesModel.decodeSize(640, 426, PictureAsk(384, 384, false)))
    }

    /** A picture's sides, the ask's and the size it decodes at. */
    private data class Case(
        val w: Int,
        val h: Int,
        val askW: Int,
        val askH: Int,
        val toW: Int,
        val toH: Int,
    ) {
        constructor(n: List<Int>) : this(n[0], n[1], n[2], n[3], n[4], n[5])
    }

    @Test
    fun oneSourceHasOneDecodeAtTheWidestAsk() {
        val requests = PictureRequests<String>()
        val got = mutableListOf<String?>()
        val job = requests.join("a", PictureAsk(384, 128, false)) { got += it }
        assertNotNull(job)
        assertNull(requests.join("a", PictureAsk(128, 640, true)) { got += it })
        assertNotNull(requests.join("b", PictureAsk(64, 64, false)) { got += "b" })
        // The rule is the cache's: a waiting entry's ask grows, a running decode's does not.
        assertTrue(cache.contains("entry.ask = wider(entry.ask, ask);"))
        assertTrue(cache.contains("entry.cover |= cover;"))
        assertEquals(PictureAsk(384, 640, true), job!!.start())
        assertNull(requests.join("a", PictureAsk(4_096, 4_096, true)) { got += it })
        assertEquals(PictureAsk(384, 640, true), job.start())
        requests.finish("a", "picture")
        assertEquals(listOf<String?>("picture", "picture", "picture"), got)
        assertNotNull(requests.join("a", PictureAsk(64, 64, false)) {})
    }

    @Test
    fun aFailedSourceIsNotAskedForAgain() {
        val requests = PictureRequests<String>()
        val got = mutableListOf<String?>()
        assertNotNull(requests.join("a", PictureAsk(64, 64, false)) { got += it })
        assertFalse(requests.hasFailed("a"))
        requests.finish("a", null)
        assertTrue(requests.hasFailed("a"))
        assertNull(requests.join("a", PictureAsk(64, 64, false)) { got += it })
        assertEquals(listOf<String?>(null, null), got)
        // A full queue is no answer about the picture: it may be asked for again.
        assertNotNull(requests.join("b", PictureAsk(64, 64, false)) { got += it })
        requests.refuse("b")
        assertFalse(requests.hasFailed("b"))
        assertNotNull(requests.join("b", PictureAsk(64, 64, false)) {})
    }

    @Test
    fun thePercentilesAreNearestRankOverTheLast64() {
        val s = ImageStats()
        assertNull(s.line(0))
        for (us in 1..100) s.decoded(us.toLong())
        // The last 64 are 37..100: the 32nd is 68, the 61st is 97.
        assertEquals(
            "images=100 decode_p50_us=68 decode_p95_us=97 bytes_held=4096 evictions=0",
            s.line(4096),
        )
        s.evicted()
        assertEquals(
            "images=100 decode_p50_us=68 decode_p95_us=97 bytes_held=0 evictions=1",
            s.line(0),
        )
        val one = ImageStats()
        one.decoded(5)
        assertEquals(
            "images=1 decode_p50_us=5 decode_p95_us=5 bytes_held=0 evictions=0",
            one.line(0),
        )
        val evictionOnly = ImageStats()
        evictionOnly.evicted()
        assertEquals(
            "images=0 decode_p50_us=0 decode_p95_us=0 bytes_held=0 evictions=1",
            evictionOnly.line(0),
        )
    }

    @Test
    fun theLineIsTheHostsFieldForField() {
        assertTrue(
            host.contains(
                "\"images={} decode_p50_us={} decode_p95_us={} bytes_held={} evictions={}\"",
            ),
        )
        assertTrue(stats.contains("let rank = (times.len() * p).div_ceil(100).max(1);"))
    }

    @Test
    fun theStateWordsAreTheGallerys() {
        val hostile = FrameworkSource.read("crates/framebind-gallery/src/images/hostile.rs")
        assertTrue(hostile.contains("ImageState::Shown => \"shown\".to_owned()"))
        assertTrue(hostile.contains("_ => \"loading\".to_owned()"))
        assertTrue(hostile.contains("ImageError::Load => \"could not load\""))
        assertTrue(sources.contains("format!(\"Picture: {}\", state.get())"))
        assertEquals("Picture: loading", ImagesModel.pictureLine(ImagesModel.LOADING))
        assertEquals("Picture: shown", ImagesModel.pictureLine(ImagesModel.SHOWN))
        assertEquals(
            "Picture: refused (could not load)",
            ImagesModel.pictureLine(ImagesModel.COULD_NOT_LOAD),
        )
    }
}
