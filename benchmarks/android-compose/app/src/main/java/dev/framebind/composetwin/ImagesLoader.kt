package dev.framebind.composetwin

import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.io.IOException
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * A picture's cache key and how to get its encoded bytes; [release] wipes what [read] fetched.
 * Both run on a pool thread.
 */
class PictureSource(
    val key: String,
    val release: () -> Unit = {},
    val read: () -> ImageDecoder.Source,
)

/**
 * The Images page's pictures, as an Android developer loads them without a library: the platform
 * `ImageDecoder` at the drawn size ([ImagesModel.decodeSize]) on a pool of
 * [ImagesModel.MAX_IMAGE_DECODE_THREADS] threads named `twin-image` with a queue of
 * [ImagesModel.MAX_PENDING_IMAGES], into an `android.util.LruCache` bounded at the image cache's
 * [ImagesModel.MAX_IMAGE_CACHE_BYTES]. One bitmap is kept for each source, as the gallery keeps
 * one picture ([PictureRequests]). The gallery's image cache evicts only pictures not drawn in
 * the last two frames, and starts the newest waiting decode first; the `LruCache` evicts the
 * least recently asked for, and the queue is in order.
 *
 * It logs the gallery's `images=` line ([ImageStats]) under the tag [LOG_TAG], at most once a
 * second and only after a decode or an eviction, for `compare.sh`'s `page:images`; the line holds
 * counts and times only. Main thread only.
 */
class ImagesLoader {
    private val stats = ImageStats()
    private val main = Handler(Looper.getMainLooper())
    private val requests = PictureRequests<ImageBitmap>()
    private var logPosted = false
    private var lastLogMs = 0L
    private var open = true

    private val cache = object : LruCache<String, ImageBitmap>(ImagesModel.MAX_IMAGE_CACHE_BYTES) {
        // The bytes the gallery's cache counts for an RGBA picture.
        override fun sizeOf(key: String, value: ImageBitmap): Int =
            value.width * value.height * ImagesModel.BYTES_PER_PIXEL

        override fun entryRemoved(
            evicted: Boolean,
            key: String,
            old: ImageBitmap,
            new: ImageBitmap?,
        ) {
            if (evicted) {
                stats.evicted()
                logSoon()
            }
        }
    }

    private val threads = AtomicInteger()
    private val pool = ThreadPoolExecutor(
        ImagesModel.MAX_IMAGE_DECODE_THREADS,
        ImagesModel.MAX_IMAGE_DECODE_THREADS,
        0L,
        TimeUnit.MILLISECONDS,
        ArrayBlockingQueue(ImagesModel.MAX_PENDING_IMAGES),
    ) { work -> Thread(work, "$THREAD_NAME-${threads.incrementAndGet()}") }

    /** The picture of source [key] when the cache holds it; starts nothing. */
    fun cached(key: String): ImageBitmap? = cache.get(key)

    /** The gallery's state word of source [key] before anything is asked for. */
    fun state(key: String): String = when {
        cached(key) != null -> ImagesModel.SHOWN
        requests.hasFailed(key) -> ImagesModel.COULD_NOT_LOAD
        else -> ImagesModel.LOADING
    }

    /**
     * [source]'s picture, handed to [done]: from the cache at once, whatever size it was decoded
     * at, else after its one decode, at a size that suits [ask]; null when it fails, or when the
     * queue is full.
     */
    fun request(source: PictureSource, ask: PictureAsk, done: (ImageBitmap?) -> Unit) {
        cached(source.key)?.let { return done(it) }
        val job = requests.join(source.key, ask, done) ?: return
        try {
            pool.execute {
                val result = try {
                    decode(source.read, job)
                } finally {
                    source.release()
                }
                main.post { finish(source.key, result) }
            }
        } catch (e: RejectedExecutionException) {
            requests.refuse(source.key)
        }
    }

    /** Stops the pool and drops what it holds; a decode still running is not shown. */
    fun close() {
        open = false
        pool.shutdownNow()
        main.removeCallbacksAndMessages(null)
        cache.evictAll()
    }

    private class Decoded(val picture: ImageBitmap, val micros: Long)

    /**
     * One decode on a pool thread, null when it fails. The time covers what the gallery's does:
     * the header and the decode into memory, in sRGB. The bytes are read before the clock
     * starts, and the copy into graphics memory comes after it stops. By default `ImageDecoder`
     * makes that copy itself inside `decodeBitmap`; asked for apart it is the same work, untimed,
     * as the gallery's upload is.
     */
    private fun decode(read: () -> ImageDecoder.Source, job: PictureRequests.Job<*>): Decoded? {
        return try {
            val source = read()
            val ask = job.start()
            val start = SystemClock.elapsedRealtimeNanos()
            val inMemory = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                val (w, h) = ImagesModel.decodeSize(info.size.width, info.size.height, ask)
                decoder.setTargetSize(w, h)
                decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            }
            val micros = (SystemClock.elapsedRealtimeNanos() - start) / NANOS_PER_MICRO
            Decoded(inGraphicsMemory(inMemory).asImageBitmap(), micros)
        } catch (e: IOException) {
            null
        } catch (e: SecurityException) {
            // A content URI whose grant ended.
            null
        }
    }

    /** [bitmap] as a hardware bitmap, its own memory freed; itself when none can be made. */
    private fun inGraphicsMemory(bitmap: Bitmap): Bitmap {
        val copy = bitmap.copy(Bitmap.Config.HARDWARE, false) ?: return bitmap
        bitmap.recycle()
        return copy
    }

    private fun finish(key: String, result: Decoded?) {
        if (!open) return
        if (result != null) {
            stats.decoded(result.micros)
            cache.put(key, result.picture)
            logSoon()
        }
        requests.finish(key, result?.picture)
    }

    /** Logs the line within a second of the first change since the last line. */
    private fun logSoon() {
        if (logPosted || !open) return
        logPosted = true
        val wait = (lastLogMs + LOG_EVERY_MS - SystemClock.uptimeMillis()).coerceAtLeast(0)
        main.postDelayed({
            logPosted = false
            lastLogMs = SystemClock.uptimeMillis()
            stats.line(cache.size())?.let { Log.i(LOG_TAG, it) }
        }, wait)
    }

    companion object {
        /** The log tag of the `images=` line, which `compare.sh` reads. */
        const val LOG_TAG = "ComposeTwin"
        private const val THREAD_NAME = "twin-image"
        private const val LOG_EVERY_MS = 1_000L
        private const val NANOS_PER_MICRO = 1_000L
    }
}
