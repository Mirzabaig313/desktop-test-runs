package dev.framebind.composetwin

import java.io.IOException
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import javax.net.ssl.SSLException

object HttpsModel {
    private const val NANOS_PER_MICRO = 1_000L

    const val REQUESTS = 10

    const val START_WAIT_MS = 1_500L

    const val NOT_SENT = "not sent yet"

    /** Without the certificate nothing is sent. The gallery sends and its plugin refuses. */
    const val NO_HOST = "no measure server in this build"

    const val WAITING = "waiting…"

    enum class Size(val path: String, val word: String, val button: String) {
        SMALL("/1mib", "1mib", "Run 1 MiB"),
        LARGE("/32mib", "32mib", "Run 32 MiB"),
    }

    fun url(host: String, size: Size): String = "https://$host${size.path}"

    fun notRun(size: Size) = "https size=${size.word} not run"

    fun running(size: Size) = "https size=${size.word} running"

    fun failed(size: Size, word: String) = "https size=${size.word} failed=$word"

    fun done(size: Size, bodyBytes: Int, timesUs: List<Long>): String {
        val sorted = timesUs.sorted()
        val median = sorted.getOrElse((sorted.size - 1) / 2) { 0L }
        val least = sorted.firstOrNull() ?: 0L
        val most = sorted.lastOrNull() ?: 0L
        return "https size=${size.word} requests=${timesUs.size} body_bytes=$bodyBytes " +
            "median_us=$median min_us=$least max_us=$most"
    }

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

    fun status(code: Int, bodyBytes: Int) = "Status $code, $bodyBytes bytes"

    fun failureWord(error: Throwable): String = when (error) {
        is SSLException -> "tls"
        is SocketTimeoutException -> "timeout"
        is ConnectException, is UnknownHostException -> "connect"
        else -> "other"
    }

    fun errorLine(word: String): String = when (word) {
        "connect" -> "no connection"
        "timeout" -> "no answer in time"
        "tls" -> "the secure connection failed"
        else -> "the request failed"
    }
}

class NewestCall {
    private var started = 0

    fun start(): Int {
        started += 1
        return started
    }

    fun isNewest(number: Int): Boolean = number == started
}
