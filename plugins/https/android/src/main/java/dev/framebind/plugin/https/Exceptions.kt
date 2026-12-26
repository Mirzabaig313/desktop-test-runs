package dev.framebind.plugin.https

import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import javax.net.ssl.SSLException

/**
 * The error code of a failed connection, from the class of [e] alone: its message is never read,
 * since it may hold a URL or a host, and the code's message is a fixed sentence.
 *
 * DNS, a refused connect and no route are [HttpsErrorCode.CONNECT]; a connect bound or a read's
 * bound that ran out is [HttpsErrorCode.TIMEOUT]; any `SSLException` (a failed handshake, an
 * untrusted or unverified peer) is [HttpsErrorCode.TLS]; every other `IOException` is
 * [HttpsErrorCode.IO].
 */
internal fun errorCodeOf(e: IOException): HttpsErrorCode =
    when (e) {
        is UnknownHostException, is ConnectException, is NoRouteToHostException ->
            HttpsErrorCode.CONNECT
        is SocketTimeoutException -> HttpsErrorCode.TIMEOUT
        is SSLException -> HttpsErrorCode.TLS
        else -> HttpsErrorCode.IO
    }
