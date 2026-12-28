package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A JVM runs none of the Android lines, so they are matched word for word. A device shows that they
 * work (`scripts/lab-secure-store.sh`).
 */
class WiringSourceTest {
    private fun code(name: String): String {
        val file = MainSources.files().single { it.name == name }
        return MainSources.stripComments(file.readText()).replace(Regex("\\s+"), " ")
    }

    private fun assertHolds(name: String, lines: String) {
        val wanted = lines.trim().replace(Regex("\\s+"), " ")
        assertTrue("$name does not hold: $wanted", wanted in code(name))
    }

    @Test
    fun theStoreAsksForTheUserAndTheFolder() {
        assertHolds(
            "SecureStorePlugin.kt",
            """
            internal fun storeOf(context: Context) = SecretStore(
                isUnlocked = { context.getSystemService(UserManager::class.java).isUserUnlocked },
                folder = { context.noBackupFilesDir },
            )
            """,
        )
        assertHolds(
            "SecureStorePlugin.kt",
            "{ host -> storeOf(host.activity.applicationContext) }, Turns.ofProcess,",
        )
        assertHolds(
            "SecretStore.kt",
            "this(isUnlocked, AndroidKeySource(), BlobFiles(folder, FileDisk), ::PlatformCipher)",
        )
    }

    @Test
    fun theKeyIsMadeWithTheseValuesAlone() {
        assertHolds(
            "AndroidKeySource.kt",
            """
            KeyGenParameterSpec.Builder(KeySpecValues.ALIAS, KeySpecValues.PURPOSES)
                .setKeySize(KeySpecValues.SIZE_BITS)
                .setBlockModes(KeySpecValues.BLOCK_MODE)
                .setEncryptionPaddings(KeySpecValues.PADDING)
                .setRandomizedEncryptionRequired(KeySpecValues.RANDOMIZED_ENCRYPTION)
                .build()
            val generator =
                KeyGenerator.getInstance(KeySpecValues.ALGORITHM, KeySpecValues.PROVIDER)
            generator.init(spec)
            return generator.generateKey()
            """,
        )
        val setters = Regex("\\.set[A-Z]\\w*").findAll(code("AndroidKeySource.kt"))
        assertEquals(4, setters.count())
    }

    @Test
    fun theLevelIsReadFromTheKey() {
        assertHolds(
            "AndroidKeySource.kt",
            """
            val factory = SecretKeyFactory.getInstance(key.algorithm, KeySpecValues.PROVIDER)
            val info = factory.getKeySpec(key, KeyInfo::class.java) as KeyInfo
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                holderAt(info.securityLevel)
            } else {
                holderWithoutLevel(info.isInsideSecureHardware)
            }
            """,
        )
        assertHolds("AndroidKeySource.kt", "private val sdk: Int = Build.VERSION.SDK_INT,")
    }

    /** No test can see a power cut, so the syncs are pinned here. */
    @Test
    fun theSyncsReachTheDisk() {
        assertHolds("Disk.kt", "override fun keep() = file.force(true)")
        assertHolds(
            "Disk.kt",
            """
            override fun syncFolder(path: Path) =
                FileChannel.open(path, StandardOpenOption.READ).use { it.force(true) }
            """,
        )
    }
}
