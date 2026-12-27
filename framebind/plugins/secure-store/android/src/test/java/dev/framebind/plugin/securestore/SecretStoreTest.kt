package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.PluginAnswer
import java.io.IOException
import java.security.ProviderException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** What the calls keep, find and delete, over real files and the JDK's cipher. */
class SecretStoreTest {
    @get:Rule val temporary = TemporaryFolder()

    private val system by lazy { FakeSystem(temporary.root) }
    private val plugin by lazy { system.plugin() }

    @Test
    fun aPutThenGetReturnsTheSecret() {
        for (size in listOf(1, 32, 16_383, 16_384)) {
            val secret = ByteArray(size) { (it * 7).toByte() }
            assertEquals(DONE, plugin.ask(put("token", secret)))
            assertEquals(found(secret), plugin.ask(get("token")))
        }
        assertEquals(listOf("token.blob"), system.files())
    }

    @Test
    fun aNewPluginReadsWhatIsKept() {
        plugin.ask(put("token", OLD))
        assertEquals(found(OLD), FakeSystem(temporary.root).withKeyOf(system).ask(get("token")))
    }

    private fun FakeSystem.withKeyOf(other: FakeSystem): SecureStorePlugin {
        keys.key = other.keys.key
        return plugin()
    }

    @Test
    fun aMissingBlobIsNotFound() {
        assertEquals(NOTHING, plugin.ask(get("token")))
        plugin.ask(put("other", OLD))
        assertEquals(NOTHING, plugin.ask(get("token")))
    }

    @Test
    fun aCallThatStoresNothingLeavesNothing() {
        plugin.ask(get("token"))
        plugin.ask(delete("token"))
        plugin.ask(security())
        plugin.ask(unlock())
        assertFalse(system.folder.exists())
        assertEquals(0, system.keys.made.get())
    }

    @Test
    fun noneIsSaidOnlyWhenNothingIsThere() {
        plugin.ask(put("token", OLD))
        // The first look misses the file, the second one finds it.
        val store = SecretStore(
            { true },
            system.keys,
            BlobFiles({ system.parent }, MissesOnce(FileDisk)),
            system.ciphers::make,
        )
        val answer = runCatching { store.get("token", Switches(ANY)) }
        assertEquals(StoreErrorCode.UNAVAILABLE, codeOf(answer))
    }

    /** Says once that a secret's file is not there. */
    private class MissesOnce(private val disk: Disk) : Disk by disk {
        private var hasMissed = false

        override fun isThere(path: java.nio.file.Path): Boolean {
            if (hasMissed || !path.toString().endsWith(".blob")) return disk.isThere(path)
            hasMissed = true
            return false
        }
    }

    @Test
    fun aPhoneThatLocksDuringAGetIsLocked() {
        var asked = 0
        system.isUserUnlocked = { asked++ == 0 }
        assertEquals(refused(StoreErrorCode.LOCKED), plugin.ask(get("token")))
        assertEquals(2, asked)
    }

    @Test
    fun aMissingKeyIsKeyLost() {
        plugin.ask(put("token", OLD))
        system.keys.key = null
        assertEquals(refused(StoreErrorCode.KEY_LOST), plugin.ask(get("token")))
        assertEquals(listOf("token.blob"), system.files())
        assertEquals("no key is made by a get", 1, system.keys.made.get())
        assertNull(system.keys.key)
    }

    @Test
    fun getNeverMakesAKey() {
        plugin.ask(get("token"))
        plugin.ask(get("token", HARDWARE))
        plugin.ask(security())
        plugin.ask(unlock(HARDWARE))
        assertEquals(0, system.keys.made.get())
    }

    @Test
    fun putMakesTheKeyOnce() {
        for (name in listOf("a", "b", "a")) plugin.ask(put(name, OLD))
        assertEquals(1, system.keys.made.get())
    }

    @Test
    fun aPutAfterALossMakesAKey() {
        plugin.ask(put("old", OLD))
        system.keys.key = null
        assertEquals(DONE, plugin.ask(put("new", NEW)))
        assertEquals(found(NEW), plugin.ask(get("new")))
        assertEquals(refused(StoreErrorCode.CORRUPT), plugin.ask(get("old")))
        assertEquals(listOf("new.blob", "old.blob"), system.files())
    }

    @Test
    fun aRefusedPutMakesNoKey() {
        system.folder.mkdirs()
        system.file("token").writeBytes(byteArrayOf(2, 1))
        plugin.ask(put("token", NEW))
        plugin.ask(put("token", NEW, HARDWARE))
        assertEquals(0, system.keys.made.get())
    }

    @Test
    fun deleteReportsWhetherABlobWasThere() {
        plugin.ask(put("token", OLD))
        assertEquals(deleted(true), plugin.ask(delete("token")))
        assertEquals(deleted(false), plugin.ask(delete("token")))
        assertEquals(NOTHING, plugin.ask(get("token")))
        assertNotNull("the key stays", system.keys.key)
    }

    @Test
    fun clearDeletesEveryBlobAndTheKey() {
        for (name in listOf("a", "b.blob", "c.tmp")) plugin.ask(put(name, OLD))
        system.file("newer").writeBytes(byteArrayOf(9, 9))
        assertEquals(DONE, plugin.ask(clear()))
        assertEquals(emptyList<String>(), system.files())
        assertNull(system.keys.key)
        assertEquals(heldBy(KeyHolder.NOT_MADE), plugin.ask(security()))
        assertEquals("a second one", DONE, plugin.ask(clear()))
    }

    @Test
    fun clearDeletesTheKeyLast() {
        plugin.ask(put("token", OLD))
        system.steps.reset()
        plugin.ask(clear())
        assertEquals("deleteKey", system.steps.seen.last())
    }

    @Test
    fun aNewNameOverTheBoundIsFull() {
        for (i in 1..256) assertEquals(DONE, plugin.ask(put("n$i", OLD)))
        assertEquals(refused(StoreErrorCode.FULL), plugin.ask(put("one-more", NEW)))
        assertEquals("an old name", DONE, plugin.ask(put("n7", NEW)))
        assertEquals(found(NEW), plugin.ask(get("n7")))
        plugin.ask(delete("n9"))
        assertEquals(DONE, plugin.ask(put("one-more", NEW)))
        assertEquals(256, system.files().size)
    }

    @Test
    fun aNameIsNotUsedBareAsAFileName() {
        val names = listOf("a", "a.blob", "a.blob.tmp", "lock", "a.", "nul")
        for (name in names) plugin.ask(put(name, name.toByteArray()))
        assertEquals(names.map { "$it.blob" }.sorted(), system.files())
        for (name in names) assertEquals(found(name.toByteArray()), plugin.ask(get(name)))
    }

    @Test
    fun aFailedWriteKeepsTheOldBlob() {
        plugin.ask(put("token", OLD))
        for (call in listOf("create", "write", "keep", "rename")) {
            system.disk.failure = call to IOException("/data/$call")
            assertEquals(refused(StoreErrorCode.IO), plugin.ask(put("token", NEW)))
            system.disk.failure = null
            // Looked at before the next call, which would sweep.
            assertEquals(listOf("token.blob"), system.files())
            assertEquals(found(OLD), plugin.ask(get("token")))
        }
    }

    /** An error here would leave the secret that was read in memory. */
    @Test
    fun aLockThatFailsToCloseChangesNothing() {
        system.disk.failure = "unlock" to IOException()
        assertEquals(DONE, plugin.ask(put("token", OLD)))
        assertEquals(found(OLD), plugin.ask(get("token")))
    }

    @Test
    fun aFolderThatIsNotKeptIsIo() {
        plugin.ask(put("token", OLD))
        system.disk.failure = "syncFolder" to IOException()
        assertEquals(refused(StoreErrorCode.IO), plugin.ask(put("token", NEW)))
        assertEquals(refused(StoreErrorCode.IO), plugin.ask(delete("token")))
    }

    @Test
    fun everyFailureOfTheDiskIsIo() {
        plugin.ask(put("token", OLD))
        val calls = mapOf(
            put("token", NEW) to listOf("makeFolder", "lock", "isThere", "read", "delete"),
            get("token") to listOf("isThere", "lock", "read"),
            delete("token") to listOf("isThere", "lock", "delete"),
            clear() to listOf("makeFolder", "lock", "names", "delete"),
        )
        for ((request, steps) in calls) {
            for (step in steps) {
                for (failure in listOf(IOException(), SecurityException(), RuntimeException())) {
                    system.disk.failure = step to failure
                    val what = "method ${request.method}, $step"
                    assertEquals(what, refused(StoreErrorCode.IO), plugin.ask(request))
                }
            }
        }
        system.disk.failure = null
        assertEquals(found(OLD), plugin.ask(get("token")))
        assertNotNull(system.keys.key)
    }

    @Test
    fun aLeftoverTempFileIsRemoved() {
        plugin.ask(put("token", OLD))
        val leftover = system.folder.resolve("other.blob.tmp")
        for (request in listOf(get("token"), put("token", OLD), delete("no"), security())) {
            leftover.writeBytes(byteArrayOf(1, 1, 5))
            plugin.ask(request)
            assertFalse("method ${request.method}", leftover.exists())
        }
    }

    @Test
    fun aLeftoverThatStaysFailsNoCall() {
        plugin.ask(put("token", OLD))
        system.disk.failure = "names" to IOException()
        assertEquals(found(OLD), plugin.ask(get("token")))
        assertEquals(DONE, plugin.ask(put("token", NEW)))
    }

    @Test
    fun aKeystoreFailureIsUnavailable() {
        plugin.ask(put("token", OLD))
        system.keys.findFailure = ProviderException("framebind.secure_store.key1")
        val unavailable = refused(StoreErrorCode.UNAVAILABLE)
        val requests = listOf(put("token", NEW), get("token"), security(), unlock())
        for (request in requests) {
            assertEquals("method ${request.method}", unavailable, plugin.ask(request))
        }
        system.keys.findFailure = null
        assertEquals("nothing is deleted", found(OLD), plugin.ask(get("token")))
    }

    @Test
    fun aFailedClearKeepsTheKey() {
        plugin.ask(put("token", OLD))
        system.keys.deleteFailure = ProviderException()
        assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(clear()))
        system.keys.deleteFailure = null
        assertEquals(DONE, plugin.ask(clear()))
    }

    /** The key is listed and cannot be used, for good: only a `clear` gets the app out of it. */
    @Test
    fun clearHealsAKeyThatCannotBeUsed() {
        plugin.ask(put("token", OLD))
        system.ciphers.unusableKey = system.keys.key
        repeat(2) {
            assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(get("token")))
            assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(put("token", NEW)))
        }
        assertEquals("no key is made over it", 1, system.keys.made.get())
        assertEquals(DONE, plugin.ask(clear()))
        assertEquals(DONE, plugin.ask(put("token", NEW)))
        assertEquals(found(NEW), plugin.ask(get("token")))
    }

    /** What the bytes show by themselves is judged before the key is looked for. */
    @Test
    fun aDamagedFileIsNotALostKey() {
        system.folder.mkdirs()
        system.file("damaged").writeBytes(ByteArray(40))
        system.file("newer").writeBytes(byteArrayOf(2, 1))
        assertEquals(refused(StoreErrorCode.CORRUPT), plugin.ask(get("damaged")))
        assertEquals(refused(StoreErrorCode.UNKNOWN_VERSION), plugin.ask(get("newer")))
    }

    @Test
    fun beforeTheFirstUnlockIsLocked() {
        // Every later check has something to say too.
        system.keys.holder = KeyHolder.SOFTWARE
        plugin.ask(put("token", OLD))
        system.file("newer").writeBytes(byteArrayOf(2, 1))
        system.isUserUnlocked = { false }
        system.steps.reset()
        val requests = listOf(
            put("token", NEW), get("token"), delete("token"), clear(), security(), unlock(),
            put("token", NEW, HARDWARE), get("token", HARDWARE), unlock(HARDWARE),
            put("newer", NEW), get("newer"),
        )
        for (request in requests) {
            val what = "method ${request.method}"
            assertEquals(what, refused(StoreErrorCode.LOCKED), plugin.ask(request))
        }
        assertEquals("the system is not asked", emptyList<String>(), system.steps.seen)
        system.isUserUnlocked = { true }
        assertEquals(found(OLD), plugin.ask(get("token")))
    }

    @Test
    fun aSystemThatDoesNotSayIsUnavailable() {
        system.isUserUnlocked = { throw SecurityException("user 0") }
        assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(get("token")))
    }

    @Test
    fun anExceptionMessageNeverCrosses() {
        val told = "/data/user/0/app/token.blob framebind.secure_store.key1"
        plugin.ask(put("token", OLD))
        val failures: List<() -> Unit> = listOf(
            { system.keys.findFailure = ProviderException(told, Exception(told)) },
            { system.keys.findFailure = NoClassDefFoundError(told) },
            { system.disk.failure = "read" to IOException(told) },
            { system.ciphers.failure = FakeCiphers.Stage.FINISH to AssertionError(told) },
        )
        for (fail in failures) {
            fail()
            val answer = plugin.ask(get("token")) as PluginAnswer.Error
            assertTrue(StoreErrorCode.entries.any { it.message == answer.message })
            assertTrue(answer.code > 0)
            system.keys.findFailure = null
            system.disk.failure = null
            system.ciphers.failure = null
        }
        val thrown = StoreException(StoreErrorCode.IO)
        assertNull(thrown.message)
        assertNull(thrown.cause)
        assertEquals(0, thrown.stackTrace.size)
        assertEquals(0, thrown.suppressed.size)
    }

    @Test
    fun aGetLeavesTheFileAlone() {
        plugin.ask(put("token", OLD))
        val before = system.file("token").readBytes()
        plugin.ask(get("token"))
        assertArrayEquals(before, system.file("token").readBytes())
    }

    private companion object {
        val OLD = "the old secret".toByteArray()
        val NEW = "the new secret".toByteArray()

        fun codeOf(result: Result<*>) = (result.exceptionOrNull() as StoreException).code
    }
}
