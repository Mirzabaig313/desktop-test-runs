package dev.framebind.plugin.securestore

import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.security.keystore.KeyInfo
import android.security.keystore.KeyProperties
import dev.framebind.plugin.securestore.LabStore.Companion.DONE
import dev.framebind.plugin.securestore.LabStore.Companion.NONE
import dev.framebind.plugin.securestore.LabStore.Companion.valueOf
import dev.framebind.plugin.securestore.LabStore.Companion.whole
import java.io.File
import java.security.InvalidAlgorithmParameterException
import java.security.KeyStore
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec

/**
 * The steps of the runs on a device. Each throws a [LabFailure], or returns the numbers it read.
 * A step that needs another state than the last one left makes it itself.
 */
internal class StoreLab(private val context: Context, private val seconds: Int) {
    private val store = LabStore(context)
    private val folder get() = File(context.noBackupFilesDir, BlobFiles.FOLDER)

    fun run(step: String): String {
        // What a full disk's step left when it was killed.
        filler().delete()
        return when (step) {
            "put-kept" -> putKept()
            "get-kept" -> getKept()
            "key-info" -> keyInfo()
            "own-iv" -> ownIv()
            "in-hardware" -> inHardware()
            "files" -> files()
            "changed-byte" -> changedByte()
            "two-processes" -> twoProcesses()
            "times" -> times()
            "loop" -> loop()
            "put-loop" -> putLoop()
            "check-whole" -> checkWhole()
            "full-disk" -> fullDisk()
            "nothing-here" -> nothingHere()
            "clear" -> "".also { expect(DONE, store.clear()) }
            else -> throw LabFailure("no such step")
        }
    }

    private fun expect(expected: String, answer: String) =
        check(expected == answer) { "$answer in place of $expected" }

    /** Secrets for a later run of the app, one byte and the largest. */
    private fun putKept(): String {
        for ((index, size) in KEPT_SIZES.withIndex()) {
            expect(DONE, store.put("kept-$size", valueOf(index + 1, size)))
        }
        return ""
    }

    private fun getKept(): String {
        for ((index, size) in KEPT_SIZES.withIndex()) {
            expect(whole(index + 1, size), store.get("kept-$size"))
        }
        return ""
    }

    /** The key in the Keystore, looked up beside the store's own code. */
    private fun key(): SecretKey {
        val keys = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        return keys.getKey(KeySpecValues.ALIAS, null) as? SecretKey
            ?: throw LabFailure("the Keystore has no key")
    }

    private fun infoOf(key: SecretKey): KeyInfo =
        SecretKeyFactory.getInstance(key.algorithm, "AndroidKeyStore")
            .getKeySpec(key, KeyInfo::class.java) as KeyInfo

    private fun keyInfo(): String {
        expect(DONE, store.put("info", valueOf(1, 32)))
        val info = infoOf(key())
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        check(info.keySize == 256) { "a key of ${info.keySize} bits" }
        check(info.blockModes.toList() == listOf("GCM")) { "another block mode" }
        check(info.encryptionPaddings.toList() == listOf("NoPadding")) { "another padding" }
        check(info.purposes == purposes) { "purposes ${info.purposes}" }
        check(info.origin == KeyProperties.ORIGIN_GENERATED) { "origin ${info.origin}" }
        check(!info.isUserAuthenticationRequired) { "the key asks for the user" }
        val holder = store.holder()
        expect(holderSaidBy(info), holder)
        return "api=${Build.VERSION.SDK_INT} holder=$holder"
    }

    @Suppress("DEPRECATION") // isInsideSecureHardware is all that API 30 has.
    private fun holderSaidBy(info: KeyInfo): String {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return if (info.isInsideSecureHardware) "TRUSTED_ENVIRONMENT" else "SOFTWARE"
        }
        return when (info.securityLevel) {
            KeyProperties.SECURITY_LEVEL_STRONGBOX -> "STRONG_BOX"
            KeyProperties.SECURITY_LEVEL_SOFTWARE -> "SOFTWARE"
            KeyProperties.SECURITY_LEVEL_UNKNOWN -> "UNKNOWN"
            else -> "TRUSTED_ENVIRONMENT"
        }
    }

    /** The Keystore makes every IV and takes none of the app's. */
    private fun ownIv(): String {
        expect(DONE, store.put("iv", valueOf(1, 32)))
        val cipher = Cipher.getInstance(KeySpecValues.TRANSFORMATION)
        try {
            cipher.init(Cipher.ENCRYPT_MODE, key(), GCMParameterSpec(128, ByteArray(12)))
        } catch (e: InvalidAlgorithmParameterException) {
            return ""
        }
        throw LabFailure("the Keystore took an IV of the app's")
    }

    /** From no key on: hardware holds the new one, or the put is refused and leaves none. */
    private fun inHardware(): String {
        expect(DONE, store.clear())
        expect("NOT_MADE", store.holder())
        val answer = store.put("hard", valueOf(3, 32), isInHardware = true)
        val holder = store.holder()
        if (answer == DONE) {
            check(holder in IN_HARDWARE) { "stored under $holder" }
            expect(whole(3, 32), store.get("hard", isInHardware = true))
        } else {
            expect("NO_HARDWARE", answer)
            expect("NOT_MADE", holder)
            expect(DONE, store.put("soft", valueOf(4, 32)))
            expect("NO_HARDWARE", store.get("soft", isInHardware = true))
            expect(whole(4, 32), store.get("soft"))
        }
        return "answer=$answer holder=$holder"
    }

    /** Where the files are: in the folder that no backup takes, and nowhere else. */
    private fun files(): String {
        expect(DONE, store.clear())
        expect(DONE, store.put("place", valueOf(1, 32)))
        val names = folder.list()?.toSet()
        check(names == setOf(".lock", "place.blob")) { "${names?.size} files in the folder" }
        check(folder.parentFile?.name == "no_backup") { "another folder" }
        val elsewhere = listOf(context.filesDir, context.cacheDir)
            .flatMap { root -> root.walk().filter { it.name.contains("place") } }
        check(elsewhere.isEmpty()) { "${elsewhere.size} files elsewhere" }
        return ""
    }

    private fun changedByte(): String {
        expect(DONE, store.put("changed", valueOf(5, 32)))
        val file = File(folder, "changed.blob")
        val bytes = file.readBytes()
        // One of the IV, one of the ciphertext and one of the tag.
        for (at in listOf(5, 20, bytes.size - 1)) {
            file.writeBytes(bytes.copyOf().also { it[at] = (it[at].toInt() xor 1).toByte() })
            expect("CORRUPT", store.get("changed"))
        }
        expect(DONE, store.clear())
        // As a backup would put it back: the key it was made with is gone.
        file.writeBytes(bytes)
        expect("KEY_LOST", store.get("changed"))
        expect("NOT_MADE", store.holder())
        expect(DONE, store.put("another", valueOf(6, 32)))
        expect("CORRUPT", store.get("changed"))
        expect(DONE, store.clear())
        return ""
    }

    /** Both processes make the first put at once, so both find no folder and no key. */
    private fun twoProcesses(): String {
        val pool = Executors.newSingleThreadExecutor()
        try {
            for (round in 1..PROCESS_ROUNDS) {
                expect(DONE, store.clear())
                folder.deleteRecursively()
                val other = pool.submit(Callable { SecondProcess.put(context, "theirs", round) })
                expect(DONE, store.put("ours", valueOf(-round, SecondProcess.SIZE_BYTES)))
                expect(DONE, other.get())
                val ours = whole(-round, SecondProcess.SIZE_BYTES)
                val theirs = whole(round, SecondProcess.SIZE_BYTES)
                expect(ours, store.get("ours"))
                expect(theirs, store.get("theirs"))
                expect(ours, SecondProcess.get(context, "ours"))
            }
        } finally {
            pool.shutdown()
        }
        return "rounds=$PROCESS_ROUNDS"
    }

    /** Medians in microseconds. */
    private fun times(): String = listOf(32, 16_384).joinToString(" ") { size ->
        val value = valueOf(7, size)
        val puts = median { expect(DONE, store.put("time", value)) }
        val gets = median { expect(whole(7, size), store.get("time")) }
        "put_$size=$puts get_$size=$gets"
    }

    private fun median(call: () -> Unit): Long {
        call()
        val all = List(TIMED_CALLS) {
            val start = SystemClock.elapsedRealtimeNanos()
            call()
            (SystemClock.elapsedRealtimeNanos() - start) / 1_000
        }
        return all.sorted()[TIMED_CALLS / 2]
    }

    /**
     * Gets and puts while the script kills the Keystore's service. A call may be refused; a key or
     * a secret that is said to be gone is a failure, and so is one that stays refused.
     */
    private fun loop(): String {
        expect(DONE, store.put("anchor", valueOf(8, 100)))
        val counts = HashMap<String, Int>()
        val end = SystemClock.elapsedRealtime() + seconds * 1_000L
        var round = 0
        while (SystemClock.elapsedRealtime() < end) {
            val read = store.get("anchor")
            check(read == whole(8, 100) || read in MAY_FAIL) { "a get said $read" }
            val stored = store.put("moving", valueOf(round++ % 100, 100))
            check(stored == DONE || stored in MAY_FAIL) { "a put said $stored" }
            for (answer in listOf(read, stored).filter { it in MAY_FAIL }) {
                counts[answer] = (counts[answer] ?: 0) + 1
            }
        }
        val last = SystemClock.elapsedRealtime() + RECOVERY_MS
        while (store.get("anchor") != whole(8, 100)) {
            check(SystemClock.elapsedRealtime() < last) { "the secret did not come back" }
        }
        return "rounds=$round refused=${counts.values.sum()}"
    }

    /** Puts until the script kills the app. */
    private fun putLoop(): String {
        for (round in generateSequence(0) { (it + 1) % 100 }) {
            expect(DONE, store.put("whole", valueOf(round, LARGEST)))
        }
        return ""
    }

    private fun checkWhole(): String {
        val read = store.get("whole")
        check(read.endsWith(" of $LARGEST")) { "after a kill: $read" }
        val left = folder.list().orEmpty().count { it.endsWith(".tmp") }
        check(left == 0) { "$left files left behind" }
        return ""
    }

    private fun filler() = File(context.cacheDir, "filler")

    /** Fills the disk, which is an emulator's only: the script runs this step nowhere else. */
    private fun fullDisk(): String {
        expect(DONE, store.put("full", valueOf(1, LARGEST)))
        var refused = 0
        try {
            fill(filler())
            var kept = 1
            for (round in 2..FULL_ROUNDS) {
                val answer = store.put("full", valueOf(round, LARGEST))
                if (answer == DONE) kept = round
                check(answer == DONE || answer == "IO") { "a put said $answer" }
                if (answer == "IO") refused++
                val read = store.get("full")
                // An `IO` that came after the rename leaves the new one.
                val allowed = listOf(whole(kept, LARGEST), whole(round, LARGEST))
                check(read in allowed) { "a get said $read" }
                if (read == whole(round, LARGEST)) kept = round
            }
        } finally {
            filler().delete()
        }
        check(refused > 0) { "the disk was never full" }
        expect(DONE, store.put("full", valueOf(1, LARGEST)))
        return "refused=$refused of ${FULL_ROUNDS - 1}"
    }

    private fun fill(file: File) {
        file.outputStream().use { out ->
            for (size in listOf(1 shl 20, 1 shl 12)) {
                val block = ByteArray(size)
                try {
                    while (true) out.write(block)
                } catch (e: java.io.IOException) {
                    // Full, to this size.
                }
            }
        }
    }

    /** A second user of the phone: nothing of the first one's is seen. */
    private fun nothingHere(): String {
        for (size in KEPT_SIZES) expect(NONE, store.get("kept-$size"))
        expect("NOT_MADE", store.holder())
        return ""
    }

    companion object {
        /** What one run can do with nobody to help. */
        val IN_ONE_RUN = listOf(
            "put-kept", "get-kept", "key-info", "own-iv", "times", "in-hardware", "files",
            "changed-byte", "two-processes",
        )
        private const val LARGEST = SecureStorePlugin.MAX_SECRET_BYTES
        private val KEPT_SIZES = listOf(1, LARGEST)
        private val IN_HARDWARE = listOf("TRUSTED_ENVIRONMENT", "STRONG_BOX")

        /** What a call may answer while the Keystore's service is away. */
        private val MAY_FAIL = listOf("UNAVAILABLE", "LOCKED")
        private const val PROCESS_ROUNDS = 20
        private const val TIMED_CALLS = 10
        private const val FULL_ROUNDS = 40
        private const val RECOVERY_MS = 30_000L
    }
}
