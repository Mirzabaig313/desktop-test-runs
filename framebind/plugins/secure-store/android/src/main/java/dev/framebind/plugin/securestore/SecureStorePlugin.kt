package dev.framebind.plugin.securestore

import android.content.Context
import android.os.UserManager
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The secure store plugin's Kotlin half, channel `framebind.secure_store`. The Rust crate is
 * `framebind-plugin-secure-store`; `plugins/secure-store/wire-vectors.txt` is the contract:
 * messages, error codes, the order of checks, and what waits or is busy.
 *
 * Storage: each secret is its own file in the no-backup folder, encrypted with AES-256-GCM under
 * one Android Keystore key. The key never enters the app's process. Other apps can neither read a
 * file nor use the key; root and code running as the app can use it. Secret names are file names
 * and are not encrypted.
 *
 * Threads: a call starts its own thread and waits for it or for the cancel, which is also the app's
 * deadline. A cancelled call returns at once while its work finishes and zero-fills what it read;
 * until then other calls are busy ([Turns]). An [UNLOCK] runs beside them and is not waited for.
 *
 * Memory: the payload, a put's copy of the secret and the array the cipher returns for a get are
 * zero-filled as soon as used, on every path, and the reply by the host once Rust has copied it.
 * The Keystore's own buffers in the process are out of reach. Nothing is logged and no answer holds
 * system text.
 */
class SecureStorePlugin internal constructor(
    private val makeStore: (PluginHost) -> SecretStore,
    internal val turns: Turns,
    private val allocate: (Int) -> ByteArray,
    private val replyFound: (secret: ByteArray) -> ByteArray,
    private val startThread: (name: String, body: () -> Unit) -> Unit,
) : Plugin {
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

    /** One per attach. */
    private class Session(val store: SecretStore) {
        val side = Turns.Side()
    }

    @Volatile private var session: Session? = null

    override fun onAttach(host: PluginHost) {
        session = Session(makeStore(host))
    }

    /** A put that has not renamed its file yet stores nothing. */
    override fun onDetach() {
        val ended = session ?: return
        session = null
        turns.close(ended.side)
    }

    override fun onCancel(callId: Long) {
        session?.let { turns.cancel(it.side, callId) }
    }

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

    /** Waits for the request's work or its cancel. */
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
                // Behind another `unlock`, a too weak key is reported first.
                store.checkStrength(request.switches)
                throw StoreException(StoreErrorCode.BUSY)
            }
        }
    }

    private fun put(current: Session, call: PluginCall, request: StoreRequest.Put) {
        val secret = request.copySecret(allocate)
        // While false no thread has the copy, so it is zero-filled here.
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
     * Runs [body] on its own thread once it is its turn. Returns when it ends or nobody waits for
     * it. False if no thread could start: the call is then answered.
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

    /** The turn is released before the answer, so the app's next call is never busy. */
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
            // UNAVAILABLE. The message may name a file or key and is not passed on.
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
        /** The constants are read by the app's generated unit test. */
        const val CHANNEL = "framebind.secure_store"

        const val MAX_MESSAGE_BYTES = 16_512

        const val SENSITIVE = true

        const val MAX_NAME_BYTES = 64

        const val MAX_SECRET_BYTES = 16_384

        const val MAX_SECRETS = 256

        internal const val PUT = 1
        internal const val GET = 2
        internal const val DELETE = 3
        internal const val CLEAR = 4
        internal const val SECURITY = 5
        internal const val UNLOCK = 6
    }
}

internal const val WORK_THREAD = "framebind-store-work"

internal const val UNLOCK_THREAD = "framebind-store-unlock"

/** A daemon thread, never joined. */
internal fun startDaemon(name: String, body: () -> Unit) =
    Thread(body, name).apply { isDaemon = true }.start()

/** Touches no file yet. */
internal fun storeOf(context: Context) = SecretStore(
    isUnlocked = { context.getSystemService(UserManager::class.java).isUserUnlocked },
    folder = { context.noBackupFilesDir },
)
