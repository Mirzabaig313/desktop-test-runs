package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.PluginAnswer
import java.security.ProviderException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** What a store that asks for hardware is told, and that nobody is kept weaker unasked. */
class KeyStrengthTest {
    @get:Rule val temporary = TemporaryFolder()

    private val system by lazy { FakeSystem(temporary.root) }
    private val plugin by lazy { system.plugin() }

    @Test
    fun aKeyInHardwarePasses() {
        for (holder in listOf(KeyHolder.TRUSTED_ENVIRONMENT, KeyHolder.STRONG_BOX)) {
            system.keys.holder = holder
            assertEquals(DONE, plugin.ask(put("token", SECRET, HARDWARE or APP_ONLY)))
            assertEquals(found(SECRET), plugin.ask(get("token", HARDWARE)))
            assertEquals(DONE, plugin.ask(unlock(HARDWARE)))
            assertEquals(heldBy(holder), plugin.ask(security(HARDWARE)))
        }
    }

    @Test
    fun aSoftwareKeyIsNoHardwareWhenHardwareIsAsked() {
        system.keys.holder = KeyHolder.SOFTWARE
        assertEquals(NO_HARDWARE, plugin.ask(put("token", SECRET, HARDWARE)))
        assertEquals(emptyList<String>(), system.files())
        assertEquals("nothing was sealed", 0, system.ciphers.secrets.size)
    }

    @Test
    fun aTooWeakNewKeyIsDeleted() {
        system.keys.holder = KeyHolder.SOFTWARE
        plugin.ask(put("token", SECRET, HARDWARE))
        assertNull(system.keys.key)
        assertEquals(1, system.keys.made.get())
    }

    @Test
    fun aTooWeakNewKeyThatStaysIsRefused() {
        system.keys.holder = KeyHolder.SOFTWARE
        system.keys.deleteFailure = ProviderException()
        assertEquals(NO_HARDWARE, plugin.ask(put("token", SECRET, HARDWARE)))
        assertEquals(NO_HARDWARE, plugin.ask(put("token", SECRET, HARDWARE)))
        assertEquals(emptyList<String>(), system.files())
    }

    @Test
    fun anOldSoftwareKeyIsNoHardwareToo() {
        system.keys.holder = KeyHolder.SOFTWARE
        plugin.ask(put("token", SECRET))
        val key = system.keys.key
        assertEquals(NO_HARDWARE, plugin.ask(put("token", OTHER, HARDWARE)))
        assertEquals(NO_HARDWARE, plugin.ask(put("another", OTHER, HARDWARE)))
        assertEquals(NO_HARDWARE, plugin.ask(unlock(HARDWARE)))
        assertSame("a key that was there stays", key, system.keys.key)
        assertEquals(found(SECRET), plugin.ask(get("token")))
    }

    @Test
    fun aSecretUnderAWeakKeyIsNotRead() {
        system.keys.holder = KeyHolder.SOFTWARE
        plugin.ask(put("token", SECRET))
        system.steps.reset()
        assertEquals(NO_HARDWARE, plugin.ask(get("token", HARDWARE)))
        assertEquals(false, "read" in system.steps.seen || "cipher" in system.steps.seen)
    }

    /** A key that takes its place in between was judged by nobody. */
    @Test
    fun theKeyThatIsJudgedIsUsed() {
        plugin.ask(put("token", SECRET))
        val judged = checkNotNull(system.keys.key)
        val other = FakeKeys.newKey()
        system.keys.holders[other] = KeyHolder.SOFTWARE
        system.keys.nextKey = other
        assertEquals(DONE, plugin.ask(put("token", OTHER, HARDWARE)))
        val blob = BlobCodec.decode(system.file("token").readBytes())
        val opened = SecretCipher(::PlatformCipher).open(judged, "token", blob)
        assertArrayEquals(OTHER, opened)
        system.keys.key = judged
        assertEquals(found(OTHER), plugin.ask(get("token", HARDWARE)))
    }

    /** With no key at the first look, one that is there at the second is judged then. */
    @Test
    fun aKeyThatComesLateIsJudged() {
        val late = FakeKeys.newKey()
        system.keys.holders[late] = KeyHolder.SOFTWARE
        system.keys.nextKey = late
        assertEquals(NO_HARDWARE, plugin.ask(put("token", SECRET, HARDWARE)))
        assertSame(late, system.keys.key)
        assertEquals(emptyList<String>(), system.files())
    }

    @Test
    fun aDoubtAboutTheLevelIsUnavailable() {
        val unavailable = refused(StoreErrorCode.UNAVAILABLE)
        plugin.ask(put("token", SECRET))
        system.keys.holder = KeyHolder.UNKNOWN
        assertEquals(unavailable, plugin.ask(get("token", HARDWARE)))
        assertEquals(unavailable, plugin.ask(put("token", OTHER, HARDWARE)))
        assertEquals(heldBy(KeyHolder.UNKNOWN), plugin.ask(security()))
        system.keys.holderFailure = ProviderException()
        assertEquals(unavailable, plugin.ask(get("token", HARDWARE)))
        assertEquals(unavailable, plugin.ask(security()))
        assertNotNull(system.keys.key)
        assertEquals(found(SECRET), plugin.ask(get("token")))
    }

    @Test
    fun anUnreadableLevelDeletesTheNewKey() {
        val unavailable = refused(StoreErrorCode.UNAVAILABLE)
        system.keys.holderFailure = ProviderException()
        assertEquals(unavailable, plugin.ask(put("token", SECRET, HARDWARE)))
        assertNull(system.keys.key)
        system.keys.holderFailure = null
        system.keys.holder = KeyHolder.UNKNOWN
        assertEquals(unavailable, plugin.ask(put("token", SECRET, HARDWARE)))
        assertNull(system.keys.key)
        assertEquals(emptyList<String>(), system.files())
    }

    @Test
    fun deleteAndClearAreNeverRefusedForTheStrength() {
        system.keys.holder = KeyHolder.SOFTWARE
        plugin.ask(put("a", SECRET))
        plugin.ask(put("b", SECRET))
        assertEquals(heldBy(KeyHolder.SOFTWARE), plugin.ask(security(HARDWARE)))
        assertEquals(deleted(true), plugin.ask(delete("a")))
        assertEquals(DONE, plugin.ask(clear()))
        assertEquals(emptyList<String>(), system.files())
    }

    @Test
    fun clearWorksWithATooWeakKey() {
        system.keys.holder = KeyHolder.SOFTWARE
        plugin.ask(put("a", SECRET))
        plugin.ask(clear())
        system.keys.holder = KeyHolder.TRUSTED_ENVIRONMENT
        assertEquals("a new key", DONE, plugin.ask(put("a", SECRET, HARDWARE)))
    }

    @Test
    fun securityAnswersWithAnUnknownSwitch() {
        plugin.ask(put("a", SECRET))
        assertEquals(heldBy(KeyHolder.TRUSTED_ENVIRONMENT), plugin.ask(security(0xff)))
    }

    /** Two faults each: the check that comes first decides. */
    @Test
    fun theChecksComeInTheirOrder() {
        system.keys.holder = KeyHolder.SOFTWARE
        for (i in 1..255) plugin.ask(put("n$i", SECRET))
        system.file("newer").writeBytes(byteArrayOf(2, 1))
        val table: List<Pair<Request, PluginAnswer>> = listOf(
            // The hardware, then what is there and the count.
            put("newer", SECRET, HARDWARE) to NO_HARDWARE,
            put("one-more", SECRET, HARDWARE) to NO_HARDWARE,
            get("newer", HARDWARE) to NO_HARDWARE,
            // What is there, then the count: this name is one of the 256.
            put("newer", SECRET) to refused(StoreErrorCode.UNKNOWN_VERSION),
            put("one-more", SECRET) to refused(StoreErrorCode.FULL),
        )
        for ((request, expected) in table) assertEquals(expected, plugin.ask(request))
        // What the Keystore says comes last.
        system.keys.findFailure = ProviderException()
        assertEquals(refused(StoreErrorCode.FULL), plugin.ask(put("one-more", SECRET)))
        assertEquals(refused(StoreErrorCode.UNKNOWN_VERSION), plugin.ask(get("newer")))
        // The request's own checks come before everything.
        system.isUserUnlocked = { false }
        assertEquals(refused(StoreErrorCode.BAD_NAME), plugin.ask(put(".x", SECRET)))
        assertEquals(refused(StoreErrorCode.TOO_WEAK), plugin.ask(unlock(4)))
        assertEquals(refused(StoreErrorCode.EMPTY), plugin.ask(put("x", ByteArray(0))))
    }

    private companion object {
        val SECRET = "secret".toByteArray()
        val OTHER = "other".toByteArray()
        val NO_HARDWARE = refused(StoreErrorCode.NO_HARDWARE)
    }
}
