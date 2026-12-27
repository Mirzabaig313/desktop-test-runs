package dev.framebind.plugin.securestore

import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.UserNotAuthenticatedException
import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import dev.framebind.plugin.securestore.FakeCiphers.Stage
import java.security.InvalidAlgorithmParameterException
import java.security.InvalidKeyException
import java.security.ProviderException
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.BadPaddingException
import javax.crypto.IllegalBlockSizeException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** What each exception of the Keystore becomes, at the step that throws it. */
class KeystoreAnswersTest {
    @get:Rule val temporary = TemporaryFolder()

    private val system by lazy { FakeSystem(temporary.root) }
    private val plugin by lazy { system.plugin() }

    /** One row: the step, what it throws, and what a get and a put answer. */
    private class Row(
        val stage: Stage,
        val failure: Throwable,
        val get: StoreErrorCode,
        val put: StoreErrorCode,
    )

    private fun inside(cause: Throwable) = IllegalBlockSizeException().apply { initCause(cause) }

    @Test
    fun eachExceptionBecomesItsAnswer() {
        val lost = StoreErrorCode.KEY_LOST
        val locked = StoreErrorCode.LOCKED
        val corrupt = StoreErrorCode.CORRUPT
        val other = StoreErrorCode.UNAVAILABLE
        val gone = KeyPermanentlyInvalidatedException()
        val closed = UserNotAuthenticatedException()
        checkRows(
            Row(Stage.BEGIN, gone, lost, other),
            Row(Stage.BEGIN, closed, locked, locked),
            Row(Stage.BEGIN, InvalidKeyException(), other, other),
            Row(Stage.BEGIN, InvalidAlgorithmParameterException(), other, other),
            Row(Stage.BEGIN, ProviderException(), other, other),
            Row(Stage.BEGIN, IllegalStateException(), other, other),
            Row(Stage.FINISH, AEADBadTagException(), corrupt, other),
            Row(Stage.FINISH, BadPaddingException(), other, other),
            Row(Stage.FINISH, inside(gone), lost, other),
            Row(Stage.FINISH, inside(closed), locked, locked),
            Row(Stage.FINISH, inside(InvalidKeyException()), other, other),
            Row(Stage.FINISH, inside(AEADBadTagException()), other, other),
            Row(Stage.FINISH, IllegalBlockSizeException(), other, other),
            Row(Stage.FINISH, ProviderException(gone), other, other),
            Row(Stage.FINISH, NullPointerException(), other, other),
            Row(Stage.FINISH, AssertionError(), other, other),
        )
    }

    private fun checkRows(vararg rows: Row) {
        plugin.ask(put("token", OLD))
        for (row in rows) {
            val what = "${row.stage} ${row.failure.javaClass.simpleName}"
            system.ciphers.failure = row.stage to row.failure
            assertEquals("get: $what", refused(row.get), plugin.ask(get("token")))
            assertEquals("put: $what", refused(row.put), plugin.ask(put("token", NEW)))
            system.ciphers.failure = null
            assertEquals("after: $what", found(OLD), plugin.ask(get("token")))
        }
        assertNotNull(system.keys.key)
        assertEquals(1, system.keys.made.get())
    }

    /**
     * The Keystore's cipher throws nothing from `updateAAD`: `doFinal` throws what was kept. The
     * fake here does the same.
     */
    @Test
    fun aFailureKeptByUpdateAadIsRead() {
        plugin.ask(put("token", OLD))
        val kept = KeyPermanentlyInvalidatedException()
        val keeping = {
            object : KeyCipher by system.ciphers.make() {
                private var failure: Throwable? = null

                override fun addAssociatedData(data: ByteArray) {
                    failure = kept
                }

                override fun finish(input: ByteArray): ByteArray? =
                    throw inside(checkNotNull(failure))
            }
        }
        val blob = BlobCodec.decode(system.file("token").readBytes())
        val key = checkNotNull(system.keys.key)
        val answer = runCatching { SecretCipher(keeping).open(key, "token", blob) }
        val thrown = answer.exceptionOrNull() as StoreException
        assertEquals(StoreErrorCode.KEY_LOST, thrown.code)
    }

    @Test
    fun aKeyThatCannotBeReadIsUnavailable() {
        plugin.ask(put("token", OLD))
        val failures = listOf(
            UnrecoverableKeyException(),
            IllegalStateException(),
            KeyPermanentlyInvalidatedException(),
        )
        for (failure in failures) {
            system.keys.findFailure = failure
            for (request in listOf(get("token"), put("token", NEW), security(), unlock())) {
                assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(request))
            }
        }
        assertEquals("no new key in its place", 1, system.keys.made.get())
    }

    @Test
    fun aKeyThatIsNotMadeIsUnavailable() {
        system.keys.makeFailure = ProviderException(IllegalStateException())
        assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(put("token", OLD)))
        assertEquals(emptyList<String>(), system.files())
        system.keys.makeFailure = null
        assertEquals(DONE, plugin.ask(put("token", OLD)))
    }

    @Test
    fun anIvOfAnotherSizeIsNotStored() {
        for (size in listOf(0, 11, 16)) {
            system.ciphers.fakeIv = ByteArray(size)
            assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(put("token", OLD)))
        }
        assertEquals(emptyList<String>(), system.files())
    }

    @Test
    fun aSealOfAnotherSizeIsNotStored() {
        for (change in listOf<(ByteArray) -> ByteArray?>({ null }, { it + 0 }, { it.copyOf(9) })) {
            system.ciphers.change = change
            assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(put("token", OLD)))
        }
        assertEquals(emptyList<String>(), system.files())
    }

    @Test
    fun anOpenedSecretOfAnotherSizeIsCorrupt() {
        plugin.ask(put("token", OLD))
        system.ciphers.change = { it.copyOf(it.size - 1) }
        assertEquals(refused(StoreErrorCode.CORRUPT), plugin.ask(get("token")))
        assertTrue(isZeroFilled(system.ciphers.secrets.last()))
        system.ciphers.change = { null }
        assertEquals(refused(StoreErrorCode.UNAVAILABLE), plugin.ask(get("token")))
    }

    private companion object {
        val OLD = "the old secret".toByteArray()
        val NEW = "the new secret".toByteArray()
    }
}
