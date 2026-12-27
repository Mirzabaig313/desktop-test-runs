package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.WireVectors.hexBytes
import dev.framebind.host.plugin.WireVectors.hexText
import java.security.KeyStore
import java.security.KeyStoreException
import javax.crypto.Cipher
import javax.crypto.spec.SecretKeySpec
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** The bytes of a file, and what a file of other bytes is. */
class BlobCodecTest {
    @get:Rule val temporary = TemporaryFolder()

    private val system by lazy { FakeSystem(temporary.root) }
    private val plugin by lazy { system.plugin() }

    /** What the other tests here stand on: the JVM has no Keystore, and its cipher's own IV. */
    @Test
    fun theJvmHasACipherAndNoKeystore() {
        assertThrows(KeyStoreException::class.java) {
            KeyStore.getInstance(KeySpecValues.PROVIDER)
        }
        val cipher = Cipher.getInstance(KeySpecValues.TRANSFORMATION)
        val key = FakeKeys.newKey()
        val ivs = List(2) {
            cipher.init(Cipher.ENCRYPT_MODE, key)
            cipher.iv
        }
        assertEquals(listOf(12, 12), ivs.map { it.size })
        assertFalse(ivs[0].contentEquals(ivs[1]))
    }

    /** One file worked out with Node's `crypto`, apart from this code. */
    @Test
    fun aFileMadeElsewhereOpens() {
        val key = SecretKeySpec(ByteArray(32) { it.toByte() }, "AES")
        val blob = BlobCodec.decode(hexBytes(FILE))
        val opened = SecretCipher(::PlatformCipher).open(key, "token", blob)
        assertArrayEquals("secret".toByteArray(), opened)
        assertEquals(FILE, hexText(BlobCodec.encode(blob)))
        assertEquals(ASSOCIATED_DATA, hexText(BlobCodec.associatedData("token")))
    }

    @Test
    fun aStoredFileHasTheLayout() {
        plugin.ask(put("token", SECRET))
        val file = system.file("token").readBytes()
        assertEquals(2 + 12 + SECRET.size + 16, file.size)
        assertArrayEquals(byteArrayOf(1, 1), file.copyOf(2))
        plugin.ask(put("token", ByteArray(16_384)))
        assertEquals(BlobCodec.MAX_BLOB_BYTES.toLong(), system.file("token").length())
        assertEquals(16_414, BlobCodec.MAX_BLOB_BYTES)
    }

    @Test
    fun twoPutsUseDifferentIvs() {
        val ivs = List(2) {
            plugin.ask(put("token", SECRET))
            hexText(system.file("token").readBytes().copyOfRange(2, 14))
        }
        assertEquals(2, ivs.toSet().size)
    }

    @Test
    fun aFlippedByteIsCorrupt() {
        plugin.ask(put("token", SECRET))
        val file = system.file("token").readBytes()
        // Every byte of the IV, of the ciphertext and of the tag.
        for (i in 2 until file.size) {
            val flipped = file.copyOf().also { it[i] = (it[i].toInt() xor 1).toByte() }
            system.file("token").writeBytes(flipped)
            assertEquals("byte $i", CORRUPT, plugin.ask(get("token")))
        }
        // A version or a key's id of 0 in front of what is whole otherwise.
        for (i in 0 until 2) {
            system.file("token").writeBytes(file.copyOf().also { it[i] = 0 })
            assertEquals("byte $i", CORRUPT, plugin.ask(get("token")))
        }
        assertEquals(listOf("token.blob"), system.files())
    }

    @Test
    fun aBlobRenamedToAnotherNameIsCorrupt() {
        plugin.ask(put("token", SECRET))
        system.file("token").renameTo(system.file("other"))
        assertEquals(CORRUPT, plugin.ask(get("other")))
    }

    @Test
    fun aBlobSealedByAnotherKeyIsCorrupt() {
        plugin.ask(put("token", SECRET))
        system.keys.key = FakeKeys.newKey()
        assertEquals(CORRUPT, plugin.ask(get("token")))
    }

    @Test
    fun aTruncatedBlobIsCorrupt() {
        plugin.ask(put("token", SECRET))
        val file = system.file("token").readBytes()
        for (size in file.indices) {
            system.file("token").writeBytes(file.copyOf(size))
            assertEquals("$size bytes", CORRUPT, plugin.ask(get("token")))
        }
        system.file("token").writeBytes(file + 0)
        assertEquals("one more", CORRUPT, plugin.ask(get("token")))
    }

    @Test
    fun aStoredSecretOfAWrongSizeIsCorrupt() {
        plugin.ask(put("token", SECRET))
        val key = checkNotNull(system.keys.key)
        for (size in listOf(0, 16_385, 40_000)) {
            val blob = SecretCipher(::PlatformCipher).seal(key, "token", ByteArray(size))
            system.file("token").writeBytes(BlobCodec.encode(blob))
            system.steps.reset()
            assertEquals("$size bytes", CORRUPT, plugin.ask(get("token")))
            assertFalse("find" in system.steps.seen)
        }
        assertEquals("a put mends it", DONE, plugin.ask(put("token", SECRET)))
    }

    @Test
    fun anUnknownVersionIsKept() {
        plugin.ask(put("other", SECRET))
        // A newer version, and a newer key's id, whatever the size.
        val heads = listOf(
            byteArrayOf(2), byteArrayOf(2, 0), byteArrayOf(-1, 1), byteArrayOf(1, 2),
            byteArrayOf(1, -1),
        )
        for (head in heads) {
            for (file in listOf(head, head + ByteArray(40), head + ByteArray(40_000))) {
                system.file("token").writeBytes(file)
                assertEquals(UNKNOWN_VERSION, plugin.ask(get("token")))
                assertEquals(UNKNOWN_VERSION, plugin.ask(put("token", SECRET)))
                assertArrayEquals(file, system.file("token").readBytes())
                assertEquals(deleted(true), plugin.ask(delete("token")))
            }
        }
        assertEquals(found(SECRET), plugin.ask(get("other")))
    }

    @Test
    fun aFileOfZerosIsReplaced() {
        plugin.ask(put("other", SECRET))
        val damaged = listOf(
            byteArrayOf(), byteArrayOf(0), ByteArray(60), byteArrayOf(1), byteArrayOf(1, 0, 7),
            byteArrayOf(0, 1), byteArrayOf(0, 2) + ByteArray(40),
        )
        for (file in damaged) {
            system.file("token").writeBytes(file)
            assertEquals(CORRUPT, plugin.ask(get("token")))
            assertEquals(DONE, plugin.ask(put("token", SECRET)))
            assertEquals(found(SECRET), plugin.ask(get("token")))
        }
    }

    private companion object {
        val SECRET = "secret".toByteArray()
        val CORRUPT = refused(StoreErrorCode.CORRUPT)
        val UNKNOWN_VERSION = refused(StoreErrorCode.UNKNOWN_VERSION)

        /** Key 00 to 1f, IV 40 to 4b, name `token`, secret `secret`. */
        const val FILE = "0101404142434445464748494a4b91dccd514348e20a16035410cd90b9ae0ecf4d16dbf0"
        const val ASSOCIATED_DATA =
            "6672616d6562696e642e7365637572655f73746f726500010105746f6b656e"
    }
}
