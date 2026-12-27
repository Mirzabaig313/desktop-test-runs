package dev.framebind.plugin.securestore

import android.content.Context
import android.os.UserManager
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The secure store plugin's Kotlin half, on channel `framebind.secure_store`; its Rust half is the
 * `framebind-plugin-secure-store` crate (`plugins/secure-store/rust`). An app lists
 * `SecureStorePlugin()` in its `HostActivity`'s `plugins`; the module declares no permission.
 * `plugins/secure-store/wire-vectors.txt` is the contract of every half: the messages, the error
 * codes ([StoreErrorCode]), the order of the checks, and what is busy and what waits.
 *
 * **What is kept.** Each secret is a file of its own in the app's folder that no backup takes,
 * encrypted with AES-256-GCM under one key in the Android Keystore ([BlobCodec], [BlobFiles],
 * [KeySpecValues]). The key never enters the app's process. No other app can read a file or use the
 * key; root and code that runs as the app can use it. The names of the secrets are the names of
 * the files, and are not encrypted.
 *
 * **Threads.** [runsOnMain] is false and [concurrency] 1. [onCall] runs on the bridge's `plugin-bg`
 * thread, starts one thread [WORK_THREAD] for the call and waits for its end or for the call's
 * cancel, which the app's deadline is too. A cancelled call lets go at once; its work goes on to
 * its end, what it read is zero-filled, and until then every call is answered
 * [StoreErrorCode.BUSY] ([Turns]). An [UNLOCK] runs on a thread [UNLOCK_THREAD] beside the others
 * and is not waited for. So at most one thread of each name is at work in the process, and none is
 * there while no call runs. [onCancel] runs on `plugin-control`, [onAttach] and [onDetach] on the
 * main thread; they touch no file and no key.
 *
 * **Secrets in memory.** The request's payload, the copy of a put's secret and the array that the
 * cipher gave for a get are zero-filled as soon as they are used, on every path, and the reply by
 * the host once Rust copied it. The Keystore's own buffers in the app's process are out of reach.
 * The plugin never logs, and no answer holds a text of the system's.
 */
class SecureStorePlugin internal constructor(
    private val makeStore: (PluginHost) -> SecretStore,
    internal val turns: Turns,
    private val allocate: (Int) -> ByteArray,
    private val replyFound: (secret: ByteArray) -> ByteArray,
    private val startThread: (name: String, body: () -> Unit) -> Unit,
) : Plugin {
    /** The plugin on the Android Keystore and the app's own folder. */
    constructor() : this(
        { host -> storeOf(host.activity.applicationContext) },
        Turns.ofProcess,
        ::ByteArray,
        StoreReply::found,
        ::startDaemon,
    )

    override val channel = CHANNEL
    override val runsOnMain = false
    override val concurrency = 1
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    /** What [onAttach] made. A plugin attached again by a later activity has a new one. */
    private class Session(val store: SecretStore) {
        val side = Turns.Side()
    }

    @Volatile private var session: Session? = null

    /** Main thread. */
    override fun onAttach(host: PluginHost) {
        session = Session(makeStore(host))
    }

    /** Main thread. A put at work that has not taken its name yet stores nothing. */
    override fun onDetach() {
        val ended = session ?: return
        session = null
        turns.close(ended.side)
    }

    /** `plugin-control`. */
    override fun onCancel(callId: Long) {
        session?.let { turns.cancel(it.side, callId) }
    }

    /** `plugin-bg`. */
    override fun onCall(call: PluginCall) {
        try {
            if (call.method !in PUT..UNLOCK) return call.unknownMethod()
            val request = StoreRequest.read(call.method, call.payload) ?: return call.badMessage()
            val current = session ?: return StoreErrorCode.UNAVAILABLE.answer(call)
            turns.waitUntilFree(current.side, call)
            request.refusal()?.let { return it.answer(call) }
            if (request is StoreRequest.Unlock) {
                unlock(current, call, request.switches)
            } else {
                work(current, call, request)
            }
        } catch (e: StoreException) {
            e.code.answer(call)
        } finally {
            call.payload.fill(0)
        }
    }

    /** Runs [request], which passed its own checks, and waits for its end or its cancel. */
    private fun work(current: Session, call: PluginCall, request: StoreRequest) {
        val store = current.store
        when (request) {
            is StoreRequest.Put -> put(current, call, request)
            is StoreRequest.Get -> runInTurn(current, call) {
                val secret = store.get(request.name, request.switches)
                try {
                    if (secret == null) StoreReply.none() else replyFound(secret)
                } finally {
                    secret?.fill(0)
                }
            }
            is StoreRequest.Delete -> runInTurn(current, call) {
                StoreReply.deleted(store.delete(request.name))
            }
            StoreRequest.Clear -> runInTurn(current, call) {
                store.clear()
                StoreReply.empty()
            }
            StoreRequest.Security -> runInTurn(current, call) {
                StoreReply.security(store.security())
            }
            is StoreRequest.Unlock -> runInTurn(current, call) {
                // Only behind another `unlock`: one that is too weak hears that first.
                store.checkStrength(request.switches)
                throw StoreException(StoreErrorCode.BUSY)
            }
        }
    }

    private fun put(current: Session, call: PluginCall, request: StoreRequest.Put) {
        val secret = request.copySecret(allocate)
        // While it is false no thread has the copy, so it is zero-filled here.
        var isHandedOver = false
        try {
            isHandedOver = runInTurn(current, call) { turn ->
                try {
                    current.store.put(request.name, secret, request.switches) {
                        turns.isWanted(turn)
                    }
                    StoreReply.empty()
                } finally {
                    secret.fill(0)
                }
            }
        } finally {
            if (!isHandedOver) secret.fill(0)
        }
    }

    /**
     * Runs [body] on a thread of its own once its turn has come, which answers [call]; returns when
     * it ended or nobody waits for it any more. False when no thread could be started: the call is
     * then answered, and [body] never runs.
     */
    private fun runInTurn(
        current: Session,
        call: PluginCall,
        body: (Turns.Turn) -> ByteArray,
    ): Boolean {
        val turn = turns.beginWork(current.side, call)
        val isStarted = start(WORK_THREAD, turn, turns::endWork, body)
        turns.waitForWork(turn)
        return isStarted
    }

    private fun unlock(current: Session, call: PluginCall, switches: Switches) {
        val turn = turns.beginUnlock(current.side, call)
            ?: return work(current, call, StoreRequest.Unlock(switches))
        start(UNLOCK_THREAD, turn, turns::endUnlock) {
            current.store.unlock(switches)
            StoreReply.empty()
        }
    }

    /** Starts the thread [name], which runs [body], gives [turn] back and answers its call. */
    private fun start(
        name: String,
        turn: Turns.Turn,
        end: (Turns.Turn) -> Unit,
        body: (Turns.Turn) -> ByteArray,
    ): Boolean = try {
        startThread(name) { runAndAnswer(turn, end, body) }
        true
    } catch (e: Throwable) {
        end(turn)
        StoreErrorCode.UNAVAILABLE.answer(turn.call)
        if (e is VirtualMachineError) throw e
        false
    }

    /**
     * On the call's own thread. The turn is free before the answer goes out, so a call that the app
     * makes right after it is never refused as busy.
     */
    private fun runAndAnswer(
        turn: Turns.Turn,
        end: (Turns.Turn) -> Unit,
        body: (Turns.Turn) -> ByteArray,
    ) {
        var reply: ByteArray? = null
        var refusal = StoreErrorCode.UNAVAILABLE
        var fatal: VirtualMachineError? = null
        try {
            reply = body(turn)
        } catch (e: StoreException) {
            refusal = e.code
        } catch (e: VirtualMachineError) {
            fatal = e
        } catch (e: Throwable) {
            // Unavailable: what it says may name a file or a key, and goes nowhere.
        }
        if (reply != null && !turns.isWanted(turn)) {
            reply.fill(0)
            reply = null
            refusal = StoreErrorCode.CANCELLED
        }
        end(turn)
        if (reply != null) turn.call.reply(reply) else refusal.answer(turn.call)
        fatal?.let { throw it }
    }

    companion object {
        /**
         * The channel's name, the Rust `CHANNEL`'s. Public constants of the class are what the
         * app's generated unit test reads, without building the plugin.
         */
        const val CHANNEL = "framebind.secure_store"

        /** The largest message either way. Rust twin `MAX_MESSAGE_BYTES`. */
        const val MAX_MESSAGE_BYTES = 16_512

        /** The Rust `Channel::secret`: a put and a get's reply hold the secret. */
        const val SENSITIVE = true

        /** The longest name of a secret. Rust twin `MAX_NAME_BYTES`. */
        const val MAX_NAME_BYTES = 64

        /** The largest secret. Rust twin `MAX_SECRET_BYTES`. */
        const val MAX_SECRET_BYTES = 16_384

        /** The most secrets of one app. Rust twin `MAX_SECRETS`. */
        const val MAX_SECRETS = 256

        // The channel's methods. Rust twins `platform::PUT` and the rest.
        internal const val PUT = 1
        internal const val GET = 2
        internal const val DELETE = 3
        internal const val CLEAR = 4
        internal const val SECURITY = 5
        internal const val UNLOCK = 6
    }
}

/** The thread of one call that is no `unlock`; at most one is at work in the process. */
internal const val WORK_THREAD = "framebind-store-work"

/** The thread of an `unlock`; at most one in the process. */
internal const val UNLOCK_THREAD = "framebind-store-unlock"

/** Starts [body] on a daemon thread [name], which ends with it and is never joined. */
internal fun startDaemon(name: String, body: () -> Unit) =
    Thread(body, name).apply { isDaemon = true }.start()

/** The store of the app. Nothing here touches a file: the folder is asked for by a call. */
internal fun storeOf(context: Context) = SecretStore(
    isUnlocked = { context.getSystemService(UserManager::class.java).isUserUnlocked },
    folder = { context.noBackupFilesDir },
)
