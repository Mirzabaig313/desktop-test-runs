package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.MainSources
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The lines that name Android's own classes, word for word: a JVM runs none of them, so a wrong
 * folder, an unlock that is not asked, a key made another way or a level that is not read would
 * pass every other test. That the lines do what they say is for a device to show
 * (`scripts/lab-secure-store.sh`).
 */
class WiringSourceTest {
    /** The code of the source [name], with no comment and each run of white space one space. */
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

    /** The whole call, so that a setter that is added shows too. */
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

    /** No test sees a power cut, so that a sync is one is held here. */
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
