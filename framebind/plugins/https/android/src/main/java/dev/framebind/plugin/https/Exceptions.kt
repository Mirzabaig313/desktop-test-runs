package dev.framebind.plugin.https

import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import javax.net.ssl.SSLException

/** Judged by the class of [e] only: its message may hold a URL or a host. */
internal fun errorCodeOf(e: IOException): HttpsErrorCode =
    when (e) {
        is UnknownHostException, is ConnectException, is NoRouteToHostException ->
            HttpsErrorCode.CONNECT
        is SocketTimeoutException -> HttpsErrorCode.TIMEOUT
        is SSLException -> HttpsErrorCode.TLS
        else -> HttpsErrorCode.IO
    }
