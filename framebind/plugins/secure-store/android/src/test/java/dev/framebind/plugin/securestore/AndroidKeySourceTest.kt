package dev.framebind.plugin.securestore

import android.security.keystore.KeyProperties
import java.io.InputStream
import java.io.OutputStream
import java.security.Key
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.KeyStoreException
import java.security.KeyStoreSpi
import java.security.UnrecoverableKeyException
import java.security.cert.Certificate
import java.util.Collections
import java.util.Date
import java.util.Enumeration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Test

/**
 * The parts of the Keystore's half that a JVM can run: when a key counts as missing, what a level
 * says, and the values the key is made with.
 */
class AndroidKeySourceTest {
    /** A key store that gives what [answers] say, one for each `getKey`. */
    private class ScriptedSpi(vararg answers: () -> Key?) : KeyStoreSpi() {
        private val left = ArrayDeque(answers.toList())
        val calls = ArrayList<String>()
        var deleteFailure: KeyStoreException? = null

        override fun engineGetKey(alias: String, password: CharArray?): Key? {
            calls += "getKey $alias"
            return left.removeFirst()()
        }

        override fun engineDeleteEntry(alias: String) {
            calls += "deleteEntry $alias"
            deleteFailure?.let { throw it }
        }

        override fun engineLoad(stream: InputStream?, password: CharArray?) = Unit
        override fun engineContainsAlias(alias: String?) = error("it hides failures")
        override fun engineAliases(): Enumeration<String> = Collections.emptyEnumeration()
        override fun engineSize() = 0
        override fun engineIsKeyEntry(alias: String?) = error("it hides failures")
        override fun engineIsCertificateEntry(alias: String?) = false
        override fun engineGetCertificate(alias: String?): Certificate? = null
        override fun engineGetCertificateChain(alias: String?): Array<Certificate>? = null
        override fun engineGetCertificateAlias(certificate: Certificate?): String? = null
        override fun engineGetCreationDate(alias: String?): Date? = null
        override fun engineSetKeyEntry(a: String?, k: Key?, p: CharArray?, c: Array<Certificate>?) =
            Unit
        override fun engineSetKeyEntry(a: String?, k: ByteArray?, c: Array<Certificate>?) = Unit
        override fun engineSetCertificateEntry(alias: String?, certificate: Certificate?) = Unit
        override fun engineStore(stream: OutputStream?, password: CharArray?) = Unit
    }

    private fun sourceOver(spi: KeyStoreSpi, sdk: Int) = AndroidKeySource(sdk) {
        object : KeyStore(spi, null, "scripted") {}.apply { load(null) }
    }

    private val key = FakeKeys.newKey()

    @Test
    fun aKeyThatIsThereIsFound() {
        for (sdk in listOf(30, 31, 36)) {
            val spi = ScriptedSpi({ key })
            assertSame(key, sourceOver(spi, sdk).find())
            assertEquals(listOf(GET), spi.calls)
        }
    }

    @Test
    fun noKeyIsCertainFromApi31() {
        val spi = ScriptedSpi({ null })
        assertNull(sourceOver(spi, 31).find())
        assertEquals(listOf(GET), spi.calls)
    }

    /** On API 30 `getKey` gives null also when the service is away. */
    @Test
    fun noKeyIsAskedTwiceOnApi30() {
        val spi = ScriptedSpi({ null }, { null })
        assertNull(sourceOver(spi, 30).find())
        assertEquals(listOf(GET, "deleteEntry framebind.secure_store.none", GET), spi.calls)
    }

    @Test
    fun aServiceThatIsAwayIsNoMissingKey() {
        val spi = ScriptedSpi({ null }, { null })
        spi.deleteFailure = KeyStoreException()
        assertThrows(KeyStoreException::class.java) { sourceOver(spi, 30).find() }
        val back = ScriptedSpi({ null }, { key })
        assertSame("it answers again", key, sourceOver(back, 30).find())
    }

    @Test
    fun aFailureIsNoMissingKey() {
        for (sdk in listOf(30, 36)) {
            val spi = ScriptedSpi({ throw UnrecoverableKeyException() })
            assertThrows(UnrecoverableKeyException::class.java) { sourceOver(spi, sdk).find() }
        }
    }

    @Test
    fun aKeyOfAnotherKindIsRefused() {
        val pair = KeyPairGenerator.getInstance("EC").generateKeyPair()
        val spi = ScriptedSpi({ pair.private })
        assertThrows(KeyStoreException::class.java) { sourceOver(spi, 36).find() }
    }

    @Test
    fun deleteDeletesTheStoresKeyAlone() {
        val spi = ScriptedSpi()
        sourceOver(spi, 36).delete()
        assertEquals(listOf("deleteEntry framebind.secure_store.key1"), spi.calls)
    }

    @Test
    fun eachLevelNamesItsHolder() {
        val table = mapOf(
            2 to KeyHolder.STRONG_BOX,
            1 to KeyHolder.TRUSTED_ENVIRONMENT,
            -1 to KeyHolder.TRUSTED_ENVIRONMENT,
            0 to KeyHolder.SOFTWARE,
            -2 to KeyHolder.UNKNOWN,
            3 to KeyHolder.UNKNOWN,
            Int.MIN_VALUE to KeyHolder.UNKNOWN,
        )
        for ((level, holder) in table) {
            assertEquals("level $level", holder, AndroidKeySource.holderAt(level))
        }
        assertEquals(KeyHolder.TRUSTED_ENVIRONMENT, AndroidKeySource.holderWithoutLevel(true))
        assertEquals(KeyHolder.SOFTWARE, AndroidKeySource.holderWithoutLevel(false))
    }

    @Test
    fun theKeySpecValuesAreThePlans() {
        assertEquals("framebind.secure_store.key1", KeySpecValues.ALIAS)
        assertEquals("AndroidKeyStore", KeySpecValues.PROVIDER)
        assertEquals("AES", KeySpecValues.ALGORITHM)
        assertEquals(256, KeySpecValues.SIZE_BITS)
        val both = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        assertEquals(both, KeySpecValues.PURPOSES)
        assertEquals("GCM", KeySpecValues.BLOCK_MODE)
        assertEquals("NoPadding", KeySpecValues.PADDING)
        assertEquals(true, KeySpecValues.RANDOMIZED_ENCRYPTION)
        assertEquals("AES/GCM/NoPadding", KeySpecValues.TRANSFORMATION)
    }

    private companion object {
        const val GET = "getKey framebind.secure_store.key1"
    }
}
