package dev.framebind.plugin.https

import android.content.pm.PackageManager
import android.os.Build
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost
import java.net.CookieHandler
import java.net.ResponseCache

/**
 * The HTTPS plugin's Kotlin half. The Rust crate `framebind-plugin-https` documents the request and
 * the wire.
 *
 * An entry is `host` (port 443) or `host:port`: a lower-case DNS name, never an IP literal. Every
 * call is checked here against this half's own hosts and caps, whatever the Rust half checked.
 *
 * Platform behaviour to know:
 * - Process-wide TLS defaults (`setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`) decide
 * this plugin's trust too, and a process-wide `java.net.Authenticator` can answer a 401 with a
 * second request carrying `Authorization`. An app keeps all three unset, third-party SDKs included;
 * the plugin does not detect them.
 * - The device's proxy settings apply; TLS stays end to end.
 * - A request without them gets a `User-Agent` naming the device's model and build, and
 * `Accept-Encoding: gzip`, whose decompression hides `Content-Encoding` and `Content-Length`. A
 * `POST`, `PUT`, `PATCH` or `DELETE` without a body gets `Content-Length: 0` and a form
 * `Content-Type`.
 *
 * Threads: up to [concurrency] calls run at once, in no promised order above 1. A DNS lookup cannot
 * be interrupted: its call holds a thread until the resolver returns, even after it is answered. At
 * activity destroy the bridge can hold the main thread up to 2 s waiting for running calls.
 *
 * Memory: one call can hold about 4 times the body cap at its peak, and there is no budget shared
 * across calls. Size the body cap and the concurrency to the Java heap.
 *
 * Privacy: a request holds URLs, tokens and bodies. Nothing is logged and no request is kept in a
 * field. The payload, header values, body and every reply array are zero-filled, the one handed to
 * `PluginCall.reply` by the host. The host, path, header names, header values sent and kept values
 * read are `String`s and cannot be wiped.
 */
class HttpsPlugin private constructor(
    given: AllowedHosts?,
    private val connector: Connector,
    private val readMetaData: ((PluginHost) -> String?)?,
    override val concurrency: Int,
) : Plugin {
    /**
     * Allows [allowedHosts], each `host` or `host:port`. @throws IllegalArgumentException if the
     * set is empty, too large, has a bad or repeated entry, or [concurrency] is outside 1 to
     * [MAX_CONCURRENCY].
     */
    @JvmOverloads
    constructor(allowedHosts: Set<String>, concurrency: Int = DEFAULT_CONCURRENCY) :
        this(AllowedHosts.of(allowedHosts), HttpsConnector(), null, concurrency)

    /**
     * Reads the allowed hosts in `onAttach` from the manifest: `<meta-data
     * android:name="dev.framebind.plugin.https.ALLOWED_HOSTS"
     * android:value="a.example,b.example:8443"/>`, with no space beside a comma. Without a valid
     * value every call is refused. The concurrency is not read from there, as the bridge needs it
     * before `onAttach`. @throws IllegalArgumentException if [concurrency] is outside 1 to
     * [MAX_CONCURRENCY].
     */
    @JvmOverloads
    constructor(concurrency: Int = DEFAULT_CONCURRENCY) :
        this(null, HttpsConnector(), ::manifestValue, concurrency)

    /** For tests. */
    internal constructor(
        allowedHosts: Set<String>,
        connector: Connector,
        concurrency: Int = DEFAULT_CONCURRENCY,
    ) : this(AllowedHosts.of(allowedHosts), connector, null, concurrency)

    /** For tests. */
    internal constructor(connector: Connector, readMetaData: (PluginHost) -> String?) :
        this(null, connector, readMetaData, DEFAULT_CONCURRENCY)

    init {
        require(concurrency in 1..MAX_CONCURRENCY) { CONCURRENCY_OUT_OF_BOUND }
    }

    override val channel = CHANNEL
    override val runsOnMain = false
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    /** Null refuses every call. */
    @Volatile private var allowed: AllowedHosts? = given

    override fun onAttach(host: PluginHost) {
        connector.attach(host)
        val read = readMetaData ?: return
        allowed = AllowedHosts.fromMetaData(read(host))
    }

    override fun onCancel(callId: Long) = connector.cancel(callId)

    /** The bridge does not interrupt a running [onCall], so its connection is closed here. */
    override fun onDetach() = connector.detach()

    override fun onCall(call: PluginCall) {
        if (call.method != SEND) {
            call.payload.fill(0)
            return call.unknownMethod()
        }
        val request = acceptedRequest(call.payload) ?: return HttpsErrorCode.REFUSED.answer(call)
        try {
            if (platformStores()) return HttpsErrorCode.PLATFORM_STORES.answer(call)
            connector.send(request, call)
        } finally {
            request.wipe()
        }
    }

    /** Null if a check fails. [payload] is zero-filled either way, before the call is answered. */
    private fun acceptedRequest(payload: ByteArray): HttpsRequest? {
        try {
            val hosts = allowed ?: return null
            val request = RequestReader.read(payload)
            var checked = false
            try {
                RequestCheck.check(request, hosts)
                checked = true
            } catch (e: RequestRefusal) {
                return null
            } finally {
                // A refusal or a throw leaves no copy unwiped.
                if (!checked) request.wipe()
            }
            return request
        } catch (e: RequestRefusal) {
            return null
        } finally {
            payload.fill(0)
        }
    }

    companion object {
        /** The constants are read by the app's generated unit test. */
        const val CHANNEL = "framebind.https"

        /** [MAX_BODY_BYTES] plus 64 KiB for the URL, headers and framing. As in the Rust half. */
        const val MAX_MESSAGE_BYTES = 33_619_968

        /** A request and a reply hold tokens and bodies. */
        const val SENSITIVE = true

        const val MAX_BODY_BYTES = 33_554_432

        const val MAX_CONNECT_TIMEOUT_MS = 30_000

        /** Milliseconds. Also the cap of a read's timeout. */
        const val MAX_DEADLINE_MS = 300_000

        const val MAX_ALLOWED_HOSTS = 16

        const val MAX_URL_BYTES = 8_192

        const val MAX_HEADERS = 64

        const val MAX_HEADER_BYTES = 32_768

        const val MAX_KEPT_HEADERS = 8

        const val MAX_KEPT_VALUE_BYTES = 1_024

        /**
         * 2, so that one stalled DNS lookup holds up no other call. Pass 1 to run calls in arrival
         * order.
         */
        const val DEFAULT_CONCURRENCY = 2

        /** Each running call can hold about 4 times its body cap. */
        const val MAX_CONCURRENCY = 8

        const val ALLOWED_HOSTS_META_DATA = "dev.framebind.plugin.https.ALLOWED_HOSTS"

        internal const val SEND = 0

        private const val CONCURRENCY_OUT_OF_BOUND = "the concurrency is not 1 to $MAX_CONCURRENCY"
    }
}

/** A connection captures these when it is opened. */
internal fun platformStores(): Boolean =
    CookieHandler.getDefault() != null || ResponseCache.getDefault() != null

private fun manifestValue(host: PluginHost): String? {
    val activity = host.activity
    val manager = activity.packageManager
    val info = try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val flags =
                PackageManager.ApplicationInfoFlags.of(PackageManager.GET_META_DATA.toLong())
            manager.getApplicationInfo(activity.packageName, flags)
        } else {
            @Suppress("DEPRECATION")
            manager.getApplicationInfo(activity.packageName, PackageManager.GET_META_DATA)
        }
    } catch (e: PackageManager.NameNotFoundException) {
        return null
    }
    return info.metaData?.getString(HttpsPlugin.ALLOWED_HOSTS_META_DATA)
}
