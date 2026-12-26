package dev.framebind.gallery

import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

/**
 * The refusals of the check the Gradle plugin generates for the manifest's plugin entries
 * (`FramebindPluginMetadataCheck.assertMatches`), driven with plugin classes of this file. The
 * generated test passes for the real plugins; this one shows that a mismatch fails it. A missing
 * `testImplementation` of JUnit is a build failure and is covered by the plugin's own tests
 * (`PluginMetadataTaskTest`), since it stops the build before a unit test exists.
 */
class PluginMetadataCheckTest {
    private fun refusal(className: String): String =
        assertThrows(AssertionError::class.java) {
            FramebindPluginMetadataCheck.assertMatches(
                className,
                CHANNEL,
                SENSITIVE,
                MAX_MESSAGE_BYTES,
            )
        }.message ?: ""

    @Test
    fun aPluginWithTheCratesValuesPasses() {
        FramebindPluginMetadataCheck.assertMatches(
            MatchingFake::class.java.name,
            CHANNEL,
            SENSITIVE,
            MAX_MESSAGE_BYTES,
        )
    }

    @Test
    fun aPluginWhoseConstructorTakesAnArgumentPasses() {
        // The check builds no plugin, so the constructor's shape is of no interest.
        FramebindPluginMetadataCheck.assertMatches(
            ConstructorWithArgumentFake::class.java.name,
            CHANNEL,
            SENSITIVE,
            MAX_MESSAGE_BYTES,
        )
    }

    @Test
    fun aDifferentLimitFails() {
        assertEquals(
            WrongLimitFake::class.java.name + ".MAX_MESSAGE_BYTES expected:<2048> but was:<4096>",
            refusal(WrongLimitFake::class.java.name),
        )
    }

    @Test
    fun aDifferentSensitiveFlagFails() {
        assertEquals(
            WrongFlagFake::class.java.name + ".SENSITIVE expected:<true> but was:<false>",
            refusal(WrongFlagFake::class.java.name),
        )
    }

    @Test
    fun aDifferentChannelFails() {
        // JUnit marks the differing part of two strings in brackets.
        assertEquals(
            WrongChannelFake::class.java.name +
                ".CHANNEL expected:<fake.[channel]> but was:<fake.[other]>",
            refusal(WrongChannelFake::class.java.name),
        )
    }

    @Test
    fun aClassThatIsNotOnTheClasspathFails() {
        assertEquals(
            "dev.framebind.gallery.NoSuchPlugin is not on the unit tests' classpath",
            refusal("dev.framebind.gallery.NoSuchPlugin"),
        )
    }

    @Test
    fun aClassThatIsNotAPluginFails() {
        assertEquals(
            NotAPluginFake::class.java.name + " is not a dev.framebind.host.plugin.Plugin",
            refusal(NotAPluginFake::class.java.name),
        )
    }

    @Test
    fun aPluginWithoutTheConstantsFails() {
        assertEquals(
            NoConstantsFake::class.java.name + " has no public CHANNEL; add `const val CHANNEL`" +
                " to its companion object",
            refusal(NoConstantsFake::class.java.name),
        )
    }

    @Test
    fun aValueThatIsNotAConstFails() {
        // A plain `val` in the companion is a private field with a getter, not a constant.
        assertEquals(
            PlainValueFake::class.java.name + " has no public CHANNEL; add `const val CHANNEL`" +
                " to its companion object",
            refusal(PlainValueFake::class.java.name),
        )
    }

    @Test
    fun aConstantOfTheWrongTypeFails() {
        assertEquals(
            WrongTypeFake::class.java.name + ".MAX_MESSAGE_BYTES is not of type Int",
            refusal(WrongTypeFake::class.java.name),
        )
    }

    private companion object {
        const val CHANNEL = "fake.channel"
        const val SENSITIVE = true
        const val MAX_MESSAGE_BYTES = 2048
    }
}

/** What every fake below needs to be a [Plugin]. */
abstract class FakePlugin : Plugin {
    override val channel = "unused"
    override val sensitive = false

    override fun onCall(call: PluginCall) = call.unknownMethod()
}

/** Declares the values the test compares against. */
class MatchingFake : FakePlugin() {
    companion object {
        const val CHANNEL = "fake.channel"
        const val SENSITIVE = true
        const val MAX_MESSAGE_BYTES = 2048
    }
}

/** The values the test compares against, on a class with no constructor without a parameter. */
@Suppress("unused")
class ConstructorWithArgumentFake(private val argument: Int) : FakePlugin() {
    companion object {
        const val CHANNEL = "fake.channel"
        const val SENSITIVE = true
        const val MAX_MESSAGE_BYTES = 2048
    }
}

/** A different message limit. */
class WrongLimitFake : FakePlugin() {
    companion object {
        const val CHANNEL = "fake.channel"
        const val SENSITIVE = true
        const val MAX_MESSAGE_BYTES = 4096
    }
}

/** A different sensitive flag. */
class WrongFlagFake : FakePlugin() {
    companion object {
        const val CHANNEL = "fake.channel"
        const val SENSITIVE = false
        const val MAX_MESSAGE_BYTES = 2048
    }
}

/** A different channel. */
class WrongChannelFake : FakePlugin() {
    companion object {
        const val CHANNEL = "fake.other"
        const val SENSITIVE = true
        const val MAX_MESSAGE_BYTES = 2048
    }
}

/** Right values on a class that is not a [Plugin]. */
class NotAPluginFake {
    companion object {
        const val CHANNEL = "fake.channel"
        const val SENSITIVE = true
        const val MAX_MESSAGE_BYTES = 2048
    }
}

/** A plugin that declares nothing as a constant. */
class NoConstantsFake : FakePlugin()

/** Plain `val`s, not `const val`s. */
class PlainValueFake : FakePlugin() {
    companion object {
        val CHANNEL = "fake.channel"
        val SENSITIVE = true
        val MAX_MESSAGE_BYTES = 2048
    }
}

/** A limit declared as a `Long`. */
class WrongTypeFake : FakePlugin() {
    companion object {
        const val CHANNEL = "fake.channel"
        const val SENSITIVE = true
        const val MAX_MESSAGE_BYTES = 2048L
    }
}
