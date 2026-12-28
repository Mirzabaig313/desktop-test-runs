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

class PictureSource(
    val key: String,
    val release: () -> Unit = {},
    val read: () -> ImageDecoder.Source,
)

class ImagesLoader {
    private val stats = ImageStats()
    private val main = Handler(Looper.getMainLooper())
    private val requests = PictureRequests<ImageBitmap>()
    private var logPosted = false
    private var lastLogMs = 0L
    private var open = true

    private val cache = object : LruCache<String, ImageBitmap>(ImagesModel.MAX_IMAGE_CACHE_BYTES) {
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

    fun cached(key: String): ImageBitmap? = cache.get(key)

    fun state(key: String): String = when {
        cached(key) != null -> ImagesModel.SHOWN
        requests.hasFailed(key) -> ImagesModel.COULD_NOT_LOAD
        else -> ImagesModel.LOADING
    }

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

    fun close() {
        open = false
        pool.shutdownNow()
        main.removeCallbacksAndMessages(null)
        cache.evictAll()
    }

    private class Decoded(val picture: ImageBitmap, val micros: Long)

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
            null
        }
    }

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
        const val LOG_TAG = "ComposeTwin"
        private const val THREAD_NAME = "twin-image"
        private const val LOG_EVERY_MS = 1_000L
        private const val NANOS_PER_MICRO = 1_000L
    }
}
