package dev.framebind.plugin.https

import android.content.pm.PackageManager
import android.os.Build
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost
import java.net.CookieHandler
import java.net.ResponseCache

/**
 * The HTTPS plugin's Kotlin half; refuses at construction (an `IllegalArgumentException` with a
 * fixed message) a set that is empty, over [MAX_ALLOWED_HOSTS] or holds an entry that is not
 * `host` or `host:port`. Its Rust twin is `framebind_plugin_https` (`plugins/https/rust`), which
 * documents the request and the wire; `plugins/https/wire-vectors.txt` holds every platform half
 * to the same layout, and the error codes 1 to 7 ([HttpsErrorCode]) are the same for every half.
 *
 * An entry is `host` (port 443) or `host:port`, the grammar of the Rust half's allowed hosts: a
 * lower-case DNS name of 1 to 253 bytes of labels of `a-z`, `0-9` and `-`, never an IP literal,
 * and a port of 1 to 65535 with no leading zero; `host` and `host:443` are the same pair.
 *
 * Every call is checked before any connection, against this half's own allowed hosts and caps,
 * whatever the Rust half checked: a request that fails is answered [HttpsErrorCode.REFUSED]
 * (code 6), and one made while a process-wide cookie handler or response cache is set is
 * answered [HttpsErrorCode.PLATFORM_STORES] (code 7). A method other than [SEND] is unknown. An
 * accepted request goes to [HttpsConnector], over the platform's `HttpsURLConnection` and its
 * trust; [onCancel] and [onDetach] disconnect the calls' connections.
 *
 * Process-wide settings: the platform copies its process-wide TLS defaults
 * (`HttpsURLConnection.setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`) into each
 * connection, so they decide this plugin's trust, and an installed process-wide
 * `java.net.Authenticator` can answer a 401 with a second request that carries an
 * `Authorization` header. An app keeps all three unset (any code in its process can set them, a
 * third-party SDK included); the plugin does not detect them. The device's proxy settings
 * apply, and TLS stays end to end to the host.
 *
 * What the platform adds: a `User-Agent` with the device's model and build when the request
 * names none (an app that cares sets its own); `Accept-Encoding: gzip` when the request names
 * none, with a decompression that hides `Content-Encoding` and `Content-Length` from the kept
 * headers; and on a `POST`, `PUT`, `PATCH` or `DELETE` with no body, `Content-Length: 0` and,
 * unless the request names one, `Content-Type: application/x-www-form-urlencoded`.
 *
 * Threads: [runsOnMain] is false, so calls run on this plugin's `plugin-bg` threads, at most
 * [concurrency] at once: the constructor's argument, 1 to [MAX_CONCURRENCY], and
 * [DEFAULT_CONCURRENCY] when it is left out. A call past them waits in the bridge's queue, or is
 * answered busy at once when other calls' payloads already wait there and its own would take
 * the waiting bytes over the bridge's 16 MiB (`MAX_QUEUED_BYTES`). With a concurrency of 1,
 * calls run one at a time in arrival order; above 1 no order between calls is promised. A call
 * whose `connect()` waits on a DNS lookup holds its thread until the resolver returns, since
 * `disconnect()` does not end the lookup (its watchdog still answers the call code 2): a lookup
 * stalled on fewer threads than [concurrency] holds no later call, and as many stalled lookups
 * as [concurrency] hold every later call until one returns. `onAttach` and `onDetach` run on
 * the main thread; `onCancel` and each call's own connect watchdog, which disconnects that
 * call's connection and answers it code 2, run on the bridge's `plugin-control` thread. At
 * activity destroy the host's bridge waits for running calls before `onDetach`, up to its
 * shutdown budget (`PluginBridge.shutdown`, `JOIN_TIMEOUT_MS`, 2 s for all its waits), so a
 * call in flight can hold the main thread that long.
 *
 * Memory: each running call builds its reply in an array of its own, up to the request's body
 * cap ([MAX_BODY_BYTES] at most) plus the reply's framing, so [concurrency] times the body cap
 * bounds the reply bodies held at once. At its worst one call holds more at the same moment:
 * its request payload, the copy of the request body, and two reply arrays during the last
 * growth or the trim, about 4 times the body cap (about 134 MB at the 32 MiB cap, for a `POST`
 * of 32 MiB answered by 32 MiB of unknown length; a `GET` with a 32 MiB reply about 67 MB). The
 * worst case is about that figure times [concurrency]. There is no budget shared across calls:
 * an app sizes its body cap and its concurrency to its Java heap, and raising one lowers the
 * room for the other.
 *
 * Privacy: a request holds URLs, tokens and bodies, a reply tokens and ciphertext. The plugin
 * never logs, keeps no request in a field, zero-fills the payload once it is read, the read
 * header values and body once the call is done, and every reply array but the one handed to
 * `PluginCall.reply`, which the host zero-fills; the host, path, header names and values sent
 * and the kept values read are `String`s, which cannot be wiped.
 */
class HttpsPlugin private constructor(
    given: AllowedHosts?,
    private val connector: Connector,
    private val readMetaData: ((PluginHost) -> String?)?,
    override val concurrency: Int,
) : Plugin {
    /**
     * The plugin allowing [allowedHosts], each `host` or `host:port`, running up to
     * [concurrency] calls at once.
     *
     * @param concurrency how many calls run at once, 1 to [MAX_CONCURRENCY];
     * [DEFAULT_CONCURRENCY] when left out, which keeps the form with the set alone for Java.
     * @throws IllegalArgumentException when the set is empty, has more than [MAX_ALLOWED_HOSTS]
     * entries, an entry that is not `host` or `host:port`, or two entries of one pair, or when
     * [concurrency] is outside 1 to [MAX_CONCURRENCY].
     */
    @JvmOverloads
    constructor(allowedHosts: Set<String>, concurrency: Int = DEFAULT_CONCURRENCY) :
        this(AllowedHosts.of(allowedHosts), HttpsConnector(), null, concurrency)

    /**
     * Reads the allowed hosts from the app's manifest in `onAttach`: the value of
     * `<meta-data android:name="dev.framebind.plugin.https.ALLOWED_HOSTS"
     * android:value="a.example,b.example:8443"/>`, entries split at each `,`, no space beside
     * one ([ALLOWED_HOSTS_META_DATA]). With no such line, or one the grammar refuses, every call
     * answers code 6. The concurrency is an argument, never meta-data: the bridge reads it once
     * at start-up, before `onAttach`.
     *
     * @param concurrency how many calls run at once, 1 to [MAX_CONCURRENCY];
     * [DEFAULT_CONCURRENCY] when left out, which keeps a no-argument constructor for Java.
     * @throws IllegalArgumentException when [concurrency] is outside 1 to [MAX_CONCURRENCY].
     */
    @JvmOverloads
    constructor(concurrency: Int = DEFAULT_CONCURRENCY) :
        this(null, HttpsConnector(), ::manifestValue, concurrency)

    /** The set form with [connector] in place of the network: the JVM tests' seam. */
    internal constructor(
        allowedHosts: Set<String>,
        connector: Connector,
        concurrency: Int = DEFAULT_CONCURRENCY,
    ) : this(AllowedHosts.of(allowedHosts), connector, null, concurrency)

    /** The manifest form with [connector], reading the meta-data's value with [readMetaData]. */
    internal constructor(connector: Connector, readMetaData: (PluginHost) -> String?) :
        this(null, connector, readMetaData, DEFAULT_CONCURRENCY)

    init {
        // A fixed message, which names the bound and never the value given.
        require(concurrency in 1..MAX_CONCURRENCY) { CONCURRENCY_OUT_OF_BOUND }
    }

    override val channel = CHANNEL
    override val runsOnMain = false
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    /** The allowed hosts: names and ports, never a request. Null refuses every call. */
    @Volatile private var allowed: AllowedHosts? = given

    /** Main thread. Gives the connector the host; the manifest form reads its hosts here. */
    override fun onAttach(host: PluginHost) {
        connector.attach(host)
        val read = readMetaData ?: return
        allowed = AllowedHosts.fromMetaData(read(host))
    }

    /** `plugin-control`. Rust dropped call [callId]: its connection is disconnected. */
    override fun onCancel(callId: Long) = connector.cancel(callId)

    /**
     * Main thread. Disconnects every open connection: the bridge answers pending calls but
     * does not interrupt a running [onCall].
     */
    override fun onDetach() = connector.detach()

    /** `plugin-bg`. Reads and checks the request, then hands it to the connector. */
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

    /**
     * The request in [payload] when it passes every check, else null; [payload] is zero-filled
     * either way before this returns, so the call is answered only after it was read.
     */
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
                // A refusal or anything else thrown leaves no copy unwiped.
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
        /**
         * The channel's name, the Rust `CHANNEL`'s. Public constants of the class are what the
         * app's generated unit test reads, without building the plugin.
         */
        const val CHANNEL = "framebind.https"

        /**
         * The largest message either way: [MAX_BODY_BYTES] plus 64 KiB for the URL, the headers
         * and the framing. Rust twin `MAX_MESSAGE_BYTES`, the channel's `max_message`.
         */
        const val MAX_MESSAGE_BYTES = 33_619_968

        /** The Rust `Channel::sensitive`: a request and a reply hold tokens and bodies. */
        const val SENSITIVE = true

        /** The largest request or response body, 32 MiB. Rust twin `MAX_BODY_BYTES`. */
        const val MAX_BODY_BYTES = 33_554_432

        /**
         * The longest connect bound a request may carry, in ms. Rust twin
         * `MAX_CONNECT_TIMEOUT_MS`.
         */
        const val MAX_CONNECT_TIMEOUT_MS = 30_000

        /**
         * The longest deadline a request may carry, in ms, and so the cap of a read's
         * `readTimeout`. Rust twin `MAX_DEADLINE_MS`.
         */
        const val MAX_DEADLINE_MS = 300_000

        /** The most entries in an allowed-host list. Rust twin `MAX_ALLOWED_HOSTS`. */
        const val MAX_ALLOWED_HOSTS = 16

        /** The longest URL, in bytes. Rust twin `MAX_URL_BYTES`. */
        const val MAX_URL_BYTES = 8_192

        /** The most request headers. Rust twin `MAX_HEADERS`. */
        const val MAX_HEADERS = 64

        /**
         * The most bytes of request header names and values together. Rust twin
         * `MAX_HEADER_BYTES`.
         */
        const val MAX_HEADER_BYTES = 32_768

        /** The most response headers a request may ask for. Rust twin `MAX_KEPT_HEADERS`. */
        const val MAX_KEPT_HEADERS = 8

        /**
         * The longest value of a kept response header, in bytes. Rust twin
         * `MAX_KEPT_VALUE_BYTES`.
         */
        const val MAX_KEPT_VALUE_BYTES = 1_024

        /**
         * How many calls run at once when a constructor is given no concurrency: 2, so one call
         * whose `connect()` waits on a DNS lookup, which `disconnect()` cannot end, holds no
         * later call while the other thread is free. An app that wants one call at a time in
         * arrival order passes 1.
         */
        const val DEFAULT_CONCURRENCY = 2

        /**
         * The most calls the plugin runs at once: a constructor's concurrency is 1 to this, and
         * a value outside throws `IllegalArgumentException` at construction. Each running call
         * may hold a reply up to its body cap, so the concurrency times the body cap bounds the
         * reply bodies held at once. At its worst one call holds about 4 times the body cap (the
         * request payload, the request body's copy, and two reply arrays during a growth or the
         * trim: about 134 MB at the 32 MiB cap), so the worst case is about that times the
         * concurrency, and an app sizes its body cap and concurrency to its Java heap.
         */
        const val MAX_CONCURRENCY = 8

        /** The `android:name` of the manifest meta-data the no-argument constructor reads. */
        const val ALLOWED_HOSTS_META_DATA = "dev.framebind.plugin.https.ALLOWED_HOSTS"

        /** The channel's one method: send a request and answer with the reply. Rust twin `SEND`. */
        internal const val SEND = 0

        /** The message of a concurrency outside 1 to [MAX_CONCURRENCY]: a fixed sentence. */
        private const val CONCURRENCY_OUT_OF_BOUND = "the concurrency is not 1 to $MAX_CONCURRENCY"
    }
}

/**
 * Whether the platform's HTTP stack is set up to store cookies or responses: a process-wide
 * `CookieHandler` or `ResponseCache`, which a connection captures when it is opened. Any thread.
 */
internal fun platformStores(): Boolean =
    CookieHandler.getDefault() != null || ResponseCache.getDefault() != null

/**
 * Main thread. The value of the app's [HttpsPlugin.ALLOWED_HOSTS_META_DATA] meta-data, or null
 * when it has none or the value is not a string.
 */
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
