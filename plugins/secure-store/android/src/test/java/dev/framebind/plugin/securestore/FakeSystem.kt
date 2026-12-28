package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.io.Closeable
import java.io.File
import java.nio.file.Path
import java.security.InvalidKeyException
import java.util.Collections
import java.util.concurrent.BlockingQueue
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import kotlin.concurrent.thread

internal class FakeKeys(private val steps: Steps) : KeySource {
    @Volatile var key: SecretKey? = null
    @Volatile var holder = KeyHolder.TRUSTED_ENVIRONMENT
    val made = AtomicInteger()

    @Volatile var nextKey: SecretKey? = null

    val holders = ConcurrentHashMap<SecretKey, KeyHolder>()

    @Volatile var findFailure: Throwable? = null
    @Volatile var makeFailure: Throwable? = null
    @Volatile var holderFailure: Throwable? = null
    @Volatile var deleteFailure: Throwable? = null

    override fun find(): SecretKey? {
        steps.step("find")
        findFailure?.let { throw it }
        return key.also { nextKey?.let { next -> key = next } }
    }

    override fun make(): SecretKey {
        steps.step("make")
        makeFailure?.let { throw it }
        made.incrementAndGet()
        return newKey().also { key = it }
    }

    override fun holderOf(key: SecretKey): KeyHolder {
        steps.step("holderOf")
        holderFailure?.let { throw it }
        return holders[key] ?: holder
    }

    override fun delete() {
        steps.step("deleteKey")
        deleteFailure?.let { throw it }
        key = null
    }

    companion object {
        fun newKey(): SecretKey =
            KeyGenerator.getInstance("AES").apply { init(KeySpecValues.SIZE_BITS) }.generateKey()
    }
}

/** Records every array that held a secret. */
internal class FakeCiphers(private val steps: Steps) {
    enum class Stage { BEGIN, ASSOCIATED_DATA, FINISH }

    val secrets: MutableList<ByteArray> = Collections.synchronizedList(ArrayList())

    @Volatile var failure: Pair<Stage, Throwable>? = null

    @Volatile var unusableKey: SecretKey? = null

    @Volatile var change: (ByteArray) -> ByteArray? = { it }

    @Volatile var fakeIv: ByteArray? = null

    fun make(): KeyCipher = object : KeyCipher {
        private val real = PlatformCipher()
        private var isOpening = false

        override fun beginSeal(key: SecretKey) {
            at(Stage.BEGIN)
            requireUsable(key)
            real.beginSeal(key)
        }

        override fun beginOpen(key: SecretKey, iv: ByteArray) {
            at(Stage.BEGIN)
            requireUsable(key)
            isOpening = true
            real.beginOpen(key, iv)
        }

        override val iv: ByteArray? get() = fakeIv ?: real.iv

        override fun addAssociatedData(data: ByteArray) {
            at(Stage.ASSOCIATED_DATA)
            real.addAssociatedData(data)
        }

        override fun finish(input: ByteArray): ByteArray? {
            if (!isOpening) secrets += input
            at(Stage.FINISH)
            val made = real.finish(input)?.let(change)
            return made.also { if (isOpening && it != null) secrets += it }
        }
    }

    private fun requireUsable(key: SecretKey) {
        if (key === unusableKey) throw InvalidKeyException("Keystore operation failed")
    }

    private fun at(stage: Stage) {
        steps.step("cipher")
        failure?.let { (failing, with) -> if (failing == stage) throw with }
    }
}

/** The real file system, with a step for each call. */
internal class StepDisk(private val steps: Steps) : Disk {
    @Volatile var failure: Pair<String, Throwable>? = null

    override fun isThere(path: Path) = at("isThere") { FileDisk.isThere(path) }

    override fun makeFolder(path: Path) = at("makeFolder") { FileDisk.makeFolder(path) }

    override fun lock(path: Path): Closeable {
        val lock = at("lock") { FileDisk.lock(path) }
        return Closeable {
            lock.close()
            failure?.let { (failing, with) -> if (failing == "unlock") throw with }
        }
    }

    override fun names(path: Path) = at("names") { FileDisk.names(path) }

    override fun read(path: Path, max: Int) = at("read") { FileDisk.read(path, max) }

    override fun create(path: Path): NewFile {
        val file = at("create") { FileDisk.create(path) }
        return object : NewFile, Closeable by file {
            /** A process dying here leaves half the file. */
            override fun write(bytes: ByteArray) {
                if (steps.isLast) file.write(bytes.copyOf(bytes.size / 2))
                at("write") { file.write(bytes) }
            }

            override fun keep() = at("keep") { file.keep() }
        }
    }

    override fun rename(from: Path, to: Path) = at("rename") { FileDisk.rename(from, to) }

    override fun delete(path: Path) = at("delete") { FileDisk.delete(path) }

    override fun syncFolder(path: Path) = at("syncFolder") { FileDisk.syncFolder(path) }

    private inline fun <T> at(name: String, call: () -> T): T {
        steps.step(name)
        failure?.let { (failing, with) -> if (failing == name) throw with }
        return call()
    }
}

/** A Keystore, a folder and one process's turns. Its plugins stand for activities. */
internal class FakeSystem(val parent: File) {
    val steps = Steps()
    val keys = FakeKeys(steps)
    val ciphers = FakeCiphers(steps)
    val disk = StepDisk(steps)
    val turns = Turns()

    val copies: MutableList<ByteArray> = Collections.synchronizedList(ArrayList())

    val replies: MutableList<ByteArray> = Collections.synchronizedList(ArrayList())

    val deaths: MutableList<Throwable> = Collections.synchronizedList(ArrayList())

    @Volatile var isUserUnlocked: () -> Boolean = { true }

    @Volatile var threadFailure: Throwable? = null

    val folder = File(parent, BlobFiles.FOLDER)

    fun file(name: String) = File(folder, "$name.blob")

    fun files(): List<String> = (folder.list() ?: emptyArray()).filter { it != ".lock" }.sorted()

    fun store() =
        SecretStore({ isUserUnlocked() }, keys, BlobFiles({ parent }, disk), ciphers::make)

    fun plugin() = SecureStorePlugin({ store() }, turns, ::copy, ::reply, ::start)
        .also { it.onAttach(TestPluginHost()) }

    private fun copy(size: Int) = ByteArray(size).also { copies += it }

    private fun reply(secret: ByteArray) = StoreReply.found(secret).also { replies += it }

    private fun start(name: String, body: () -> Unit) {
        threadFailure?.let { throw it }
        startDaemon(name) {
            try {
                body()
            } catch (e: VirtualMachineError) {
                deaths += e
            }
        }
    }
}

internal class Made(val call: PluginCall, private val answers: BlockingQueue<PluginAnswer>) {
    fun answer(): PluginAnswer =
        checkNotNull(answers.poll(HANG_S, TimeUnit.SECONDS)) { "no answer" }

    val hasAnswer: Boolean get() = answers.isNotEmpty()
}

private val nextId = AtomicInteger(1)

internal fun SecureStorePlugin.make(request: Request): Made {
    val made = prepare(request)
    PluginTesting.runOnCall(this, made.call)
    return made
}

internal fun SecureStorePlugin.prepare(request: Request, id: Long? = null): Made {
    val answers = LinkedBlockingQueue<PluginAnswer>()
    val number = id ?: nextId.getAndIncrement().toLong()
    val payload = request.payload.copyOf()
    val call = PluginTesting.forTest(this, number, request.method, payload) { answers += it }
    return Made(call, answers)
}

internal fun SecureStorePlugin.makeBeside(request: Request, steps: Steps): Made {
    val made = prepare(request)
    thread(isDaemon = true) {
        PluginTesting.runOnCall(this, made.call)
        steps.callReturned()
    }
    return made
}

internal fun SecureStorePlugin.cancel(made: Made) {
    PluginTesting.cancelForTest(made.call)
    onCancel(made.call.id)
}

internal fun SecureStorePlugin.ask(request: Request): PluginAnswer = make(request).answer()

internal fun SecureStorePlugin.askUntilFree(request: Request): PluginAnswer {
    val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(HANG_S)
    while (true) {
        val answer = ask(request)
        if (answer != refused(StoreErrorCode.BUSY)) return answer
        check(System.nanoTime() < end) { "still busy" }
        Thread.yield()
    }
}

/** Written field by field as the vectors' header says. */
internal class Request(val method: Int, val payload: ByteArray)

internal const val ANY = 0
internal const val APP_ONLY = 1
internal const val HARDWARE = 2

internal fun put(name: String, secret: ByteArray, switches: Int = ANY) =
    Request(1, MessageWriter().u8(1).u8(switches).str(name).bytes(secret).finish())

internal fun get(name: String, switches: Int = ANY) =
    Request(2, MessageWriter().u8(1).u8(switches).str(name).finish())

internal fun delete(name: String) = Request(3, MessageWriter().u8(1).str(name).finish())

internal fun clear() = Request(4, byteArrayOf(1))

internal fun security(switches: Int = ANY) = Request(5, byteArrayOf(1, switches.toByte()))

internal fun unlock(switches: Int = ANY) = Request(6, byteArrayOf(1, switches.toByte()))

internal val DONE = PluginAnswer.Reply(byteArrayOf(1))
internal val NOTHING = PluginAnswer.Reply(byteArrayOf(1, 0))

internal fun found(secret: ByteArray) =
    PluginAnswer.Reply(MessageWriter().u8(1).u8(1).bytes(secret).finish())

internal fun deleted(wasThere: Boolean) =
    PluginAnswer.Reply(byteArrayOf(1, if (wasThere) 1 else 0))

internal fun heldBy(holder: KeyHolder) =
    PluginAnswer.Reply(byteArrayOf(1, 1, holder.code.toByte()))

internal fun refused(code: StoreErrorCode) = PluginAnswer.Error(code.code, code.message)
