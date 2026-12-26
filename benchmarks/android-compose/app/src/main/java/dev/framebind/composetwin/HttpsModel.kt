package dev.framebind.composetwin

import java.io.IOException
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import javax.net.ssl.SSLException

/**
 * The plain parts of the HTTPS page, the twin of the gallery's HTTPS lab screen
 * (`crates/framebind-gallery/src/plugins/https/`): the measure server's URLs, the run's numbers
 * and the lines the page shows. The lines are the gallery's, word for word, so `compare.sh`'s
 * `page:https` reads both apps with one parser. Plain Kotlin, so the JVM tests can read it.
 */
object HttpsModel {
    private const val NANOS_PER_MICRO = 1_000L

    /** How many requests a run sends, the gallery's `REQUESTS`. */
    const val REQUESTS = 10

    /**
     * How long a run waits between its tap and its first timed request, in ms, for both replies:
     * the gallery's `START_WAIT_MS` (`plugins/https/lab.rs`). The button's ripple keeps the CPU
     * clock up and lasts about as long as a 1 MiB run, so a run timed from the tap is not
     * comparable.
     */
    const val START_WAIT_MS = 1_500L

    /** The card's line before the first tap, the gallery's `NOT_SENT`. */
    const val NOT_SENT = "not sent yet"

    /**
     * A build without the measure server's certificate has no host and sends nothing. The
     * gallery's card sends in every build instead, and its plugin refuses the request there.
     */
    const val NO_HOST = "no measure server in this build"

    /** The card's line while its call is pending, the gallery's `WAITING`. */
    const val WAITING = "waiting…"

    /** The measure server's two replies, as the gallery's `Size`. */
    enum class Size(val path: String, val word: String, val button: String) {
        SMALL("/1mib", "1mib", "Run 1 MiB"),
        LARGE("/32mib", "32mib", "Run 32 MiB"),
    }

    /** The URL of reply [size] on the measure server at [host] (`host` or `host:port`). */
    fun url(host: String, size: Size): String = "https://$host${size.path}"

    /** The run line before a run. */
    fun notRun(size: Size) = "https size=${size.word} not run"

    /** The run line while it runs. */
    fun running(size: Size) = "https size=${size.word} running"

    /** The run line of a failed run: [word] is one of the gallery's failure words. */
    fun failed(size: Size, word: String) = "https size=${size.word} failed=$word"

    /**
     * The run line of a finished run: [timesUs] holds each request's time in µs, the median the
     * lower of the two middle values, as the gallery's `measure`.
     */
    fun done(size: Size, bodyBytes: Int, timesUs: List<Long>): String {
        val sorted = timesUs.sorted()
        val median = sorted.getOrElse((sorted.size - 1) / 2) { 0L }
        val least = sorted.firstOrNull() ?: 0L
        val most = sorted.lastOrNull() ?: 0L
        return "https size=${size.word} requests=${timesUs.size} body_bytes=$bodyBytes " +
            "median_us=$median min_us=$least max_us=$most"
    }

    /**
     * One run of [size] on the calling worker thread: [wait] for [START_WAIT_MS], then
     * [REQUESTS] calls of [fetch] (one request, its body's length), each timed with [clockNs].
     * Gives the run line, at the first error the failed one, and null with nothing sent when the
     * page closed in the wait ([isOpen]).
     */
    fun run(
        size: Size,
        wait: (Long) -> Unit,
        isOpen: () -> Boolean,
        clockNs: () -> Long,
        fetch: () -> Int,
    ): String? {
        wait(START_WAIT_MS)
        if (!isOpen()) return null
        val timesUs = ArrayList<Long>(REQUESTS)
        var bodyBytes = 0
        repeat(REQUESTS) {
            val start = clockNs()
            bodyBytes = try {
                fetch()
            } catch (e: IOException) {
                return failed(size, failureWord(e))
            }
            timesUs.add((clockNs() - start) / NANOS_PER_MICRO)
        }
        return done(size, bodyBytes, timesUs)
    }

    /** The card's line for an answer. */
    fun status(code: Int, bodyBytes: Int) = "Status $code, $bodyBytes bytes"

    /** The gallery's failure word for what the connection threw. */
    fun failureWord(error: Throwable): String = when (error) {
        is SSLException -> "tls"
        is SocketTimeoutException -> "timeout"
        is ConnectException, is UnknownHostException -> "connect"
        else -> "other"
    }

    /** The card's fixed line for failure [word], the gallery's line of the same failure. */
    fun errorLine(word: String): String = when (word) {
        "connect" -> "no connection"
        "timeout" -> "no answer in time"
        "tls" -> "the secure connection failed"
        else -> "the request failed"
    }
}

/**
 * The newest call of one button: each start gets a number, and only the newest call's value is
 * shown, as the gallery's card keeps a replaced call's value off its line. Main thread only.
 */
class NewestCall {
    private var started = 0

    /** A new call's number; every call before it is no longer the newest. */
    fun start(): Int {
        started += 1
        return started
    }

    /** Whether call [number] is still the newest. */
    fun isNewest(number: Int): Boolean = number == started
}
