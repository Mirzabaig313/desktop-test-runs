package dev.framebind.host

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PluginDeliveryTest {
    @Test
    fun noSurfacePostsADelivery() {
        assertTrue(PluginDelivery.posts(hasSurface = false, started = true, quiet = false))
        assertTrue(PluginDelivery.posts(hasSurface = false, started = false, quiet = false))
    }

    @Test
    fun aStoppedActivityPostsOneWithItsSurface() {
        assertTrue(PluginDelivery.posts(hasSurface = true, started = false, quiet = false))
    }

    @Test
    fun aStartedActivityWithASurfaceLeavesItToFrames() {
        assertFalse(PluginDelivery.posts(hasSurface = true, started = true, quiet = false))
    }

    @Test
    fun aDeliveryThatRanNothingPostsNoOther() {
        assertFalse(PluginDelivery.posts(hasSurface = false, started = false, quiet = true))
        assertFalse(PluginDelivery.posts(hasSurface = true, started = false, quiet = true))
    }
}
