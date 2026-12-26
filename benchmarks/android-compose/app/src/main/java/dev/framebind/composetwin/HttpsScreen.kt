package dev.framebind.composetwin

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.compose.foundation.layout.Column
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
import androidx.compose.ui.unit.dp
import java.io.IOException
import java.net.URL
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.HttpsURLConnection

/**
 * The HTTPS page (`--es open https`): the gallery's HTTPS lab screen as a Compose page, for the
 * HTTPS plugin's comparison (rule 17). The same card ("Send request": one `GET` of the small
 * reply, its status) and the same runs (a wait of [HttpsModel.START_WAIT_MS], then
 * [HttpsModel.REQUESTS] `GET`s of a reply, one after another, each timed from the call to the
 * `ByteArray` in hand), with the gallery's lines. The
 * requests are direct `HttpsURLConnection` calls on a thread of their own, as an Android developer
 * writes them without a library. The host is the measure server's in a build made with
 * `-Pframebind.labHttpsCa=<pem>`, none in any other (build.gradle.kts).
 */
@Composable
fun HttpsScreen() {
    val host = BuildConfig.LAB_HTTPS_HOST
    val page = remember { HttpsPage(host) }
    DisposableEffect(page) { onDispose { page.close() } }
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.space.l.dp),
    ) {
        Text("HTTPS", style = MaterialTheme.typography.headlineSmall)
        AppCard {
            CardHeader("HTTPS", "measure server")
            AppButton("Send request", ButtonVariant.FILLED, page::send)
            Text(page.cardLine, style = MaterialTheme.typography.bodyLarge)
        }
        AppCard {
            CardHeader("Runs", "for compare.sh")
            for (size in HttpsModel.Size.entries) {
                AppButton(size.button, ButtonVariant.FILLED, { page.run(size) })
                Text(page.runLine(size), style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

/**
 * The page's state and its requests. Each request runs on a thread of its own; its line is set on
 * the main thread, and only the newest call of a button sets it ([NewestCall]). [close] stops
 * lines from arriving once the page is gone.
 */
private class HttpsPage(private val host: String) {
    var cardLine by mutableStateOf(HttpsModel.NOT_SENT)
        private set
    private val runLines = HttpsModel.Size.entries.associateWith {
        mutableStateOf(HttpsModel.notRun(it))
    }
    private val cardCall = NewestCall()
    private val runCalls = HttpsModel.Size.entries.associateWith { NewestCall() }
    private val main = Handler(Looper.getMainLooper())
    private val open = AtomicBoolean(true)

    fun runLine(size: HttpsModel.Size): String = runLines.getValue(size).value

    fun send() {
        if (host.isEmpty()) {
            cardLine = HttpsModel.NO_HOST
            return
        }
        cardLine = HttpsModel.WAITING
        val number = cardCall.start()
        background {
            val line = try {
                val (code, body) = fetch(HttpsModel.url(host, HttpsModel.Size.SMALL))
                HttpsModel.status(code, body.size)
            } catch (e: IOException) {
                HttpsModel.errorLine(HttpsModel.failureWord(e))
            }
            onMain { if (cardCall.isNewest(number)) cardLine = line }
        }
    }

    fun run(size: HttpsModel.Size) {
        val line = runLines.getValue(size)
        if (host.isEmpty()) {
            line.value = HttpsModel.failed(size, "config")
            return
        }
        line.value = HttpsModel.running(size)
        val calls = runCalls.getValue(size)
        val number = calls.start()
        background {
            val result = measure(size)
            if (result != null) onMain { if (calls.isNewest(number)) line.value = result }
        }
    }

    fun close() = open.set(false)

    /** A run of [size] on its own thread, which sleeps through the start wait. */
    private fun measure(size: HttpsModel.Size): String? {
        val url = HttpsModel.url(host, size)
        return HttpsModel.run(
            size,
            wait = Thread::sleep,
            isOpen = open::get,
            clockNs = SystemClock::elapsedRealtimeNanos,
            fetch = { fetch(url).second.size },
        )
    }

    /**
     * One `GET` of [url]: its status and its body read whole into a `ByteArray`. No cache and no
     * redirects, as the plugin's; the stream is closed, so the connection goes back to the
     * platform's keep-alive pool, as the plugin's does.
     */
    private fun fetch(url: String): Pair<Int, ByteArray> {
        val connection = URL(url).openConnection() as HttpsURLConnection
        connection.useCaches = false
        connection.instanceFollowRedirects = false
        connection.connectTimeout = CONNECT_TIMEOUT_MS
        connection.readTimeout = READ_TIMEOUT_MS
        val code = connection.responseCode
        val stream =
            if (code >= FIRST_ERROR_STATUS) connection.errorStream else connection.inputStream
        val body = stream?.use { it.readBytes() } ?: ByteArray(0)
        return code to body
    }

    private fun background(work: () -> Unit) {
        Thread(work, THREAD_NAME).start()
    }

    private fun onMain(set: () -> Unit) {
        main.post { if (open.get()) set() }
    }

    private companion object {
        const val THREAD_NAME = "twin-https"
        /** The plugin's default connect bound (`DEFAULT_CONNECT_TIMEOUT_MS`). */
        const val CONNECT_TIMEOUT_MS = 10_000
        /** The plugin's default deadline (`DEFAULT_DEADLINE_MS`), as a read bound. */
        const val READ_TIMEOUT_MS = 30_000
        const val FIRST_ERROR_STATUS = 400
    }
}
