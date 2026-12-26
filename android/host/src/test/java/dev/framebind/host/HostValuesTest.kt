package dev.framebind.host

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The info array `HostActivity` hands to `nativeCreate`, filled from a fake source (plain
 * Kotlin: the activity's own source reads `Context` and `Build`, which run on a phone only), and
 * the colour resources the accent is read from at each API level.
 */
class HostValuesTest {
    private class Fake(
        override val filesDir: String? = "/data/files",
        override val cacheDir: String? = "/data/cache",
        override val noBackupDir: String? = "/data/no_backup",
        override val versionName: String? = "1.2.3",
        override val osVersion: String? = "16",
        override val maker: String? = "Maker",
        override val model: String? = "Model",
    ) : HostValues.Source

    @Test
    fun eachValueGoesToItsSlot() {
        val info = HostValues.info(Fake())
        assertEquals(HostValues.INFO_LENGTH, info.size)
        assertEquals("/data/files", info[HostValues.INFO_FILES])
        assertEquals("/data/cache", info[HostValues.INFO_CACHE])
        assertEquals("/data/no_backup", info[HostValues.INFO_NO_BACKUP])
        assertEquals("1.2.3", info[HostValues.INFO_APP_VERSION])
        assertEquals("16", info[HostValues.INFO_OS_VERSION])
        assertEquals("Maker", info[HostValues.INFO_MAKER])
        assertEquals("Model", info[HostValues.INFO_MODEL])
    }

    @Test
    fun anUnknownValueStaysNull() {
        val info = HostValues.info(Fake(versionName = null, model = null))
        assertNull(info[HostValues.INFO_APP_VERSION])
        assertNull(info[HostValues.INFO_MODEL])
        assertEquals("Maker", info[HostValues.INFO_MAKER])
    }

    @Test
    fun theAccentResourcesFollowCompose() {
        // Material 3's dynamic schemes read the primary pair from 34, the accent palette's 600
        // and 200 tones from 31; below 31 there is no accent.
        assertArrayEquals(
            intArrayOf(
                android.R.color.system_primary_light,
                android.R.color.system_primary_dark,
            ),
            HostValues.accentResources(34),
        )
        assertArrayEquals(
            intArrayOf(android.R.color.system_accent1_600, android.R.color.system_accent1_200),
            HostValues.accentResources(31),
        )
        assertArrayEquals(
            intArrayOf(android.R.color.system_accent1_600, android.R.color.system_accent1_200),
            HostValues.accentResources(33),
        )
        assertNull(HostValues.accentResources(30))
    }
}
