package dev.framebind.host

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * How `HostActivity` hands the app's `AssetManager` to Rust (`RustBridge.nativeSetAssets`), read
 * from the source: the unit tests run on the JVM without the native library or an activity, so
 * the call itself, and Rust's refusal of a wrong object (`IsInstanceOf`), run on a phone only.
 * Rust's `the_bridge_declares_the_assets_export` checks the export against the declaration.
 */
class AssetsHandOffTest {
    private val activity =
        RepositoryFile("android/host/src/main/java/dev/framebind/host/HostActivity.kt").text
    private val bridge =
        RepositoryFile("android/host/src/main/java/dev/framebind/host/RustBridge.kt").text

    /** The body of `onCreate`: from its head to the next function at the same indent. */
    private fun onCreateBody(): String {
        val head = "    override fun onCreate(savedInstanceState: Bundle?) {"
        val start = activity.indexOf(head)
        assertTrue("HostActivity has no onCreate", start >= 0)
        val end = Regex("\n    (override |private |internal |public )?fun ")
            .find(activity, start + head.length)?.range?.first
            ?: activity.length
        return activity.substring(start, end)
    }

    @Test
    fun onCreateHandsTheAssetsOnce() {
        val call = "RustBridge.nativeSetAssets(host, assets)"
        assertEquals("one call in HostActivity", 1, activity.split(call).size - 1)
        val body = onCreateBody()
        val at = body.indexOf(call)
        assertTrue("the call is in onCreate", at >= 0)
        val created = body.indexOf("HostValues.create(this, fontPath)")
        val failed = body.indexOf("if (host == 0L) {")
        assertTrue("after the host is made", created in 0 until at)
        assertTrue("after a failed start returned", failed in 0 until at)
    }

    @Test
    fun theDeclarationNamesTheMainThread() {
        val declared = "@JvmStatic external fun nativeSetAssets(handle: Long, assets: AssetManager)"
        val at = bridge.indexOf(declared)
        assertTrue("RustBridge declares $declared", at >= 0)
        val kdoc = bridge.substring(bridge.lastIndexOf("/**", at), at)
        assertTrue("its KDoc names the main thread", kdoc.contains("Main thread"))
    }
}
