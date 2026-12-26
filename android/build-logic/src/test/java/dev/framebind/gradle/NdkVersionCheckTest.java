package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;

import java.io.File;
import org.gradle.api.GradleException;
import org.junit.Test;

/** The NDK version check on its own; {@link FramebindAppPluginTest} runs it in a build. */
public class NdkVersionCheckTest {
    private final File buildFile = new File("/a/app/build.gradle.kts");

    @Test
    public void theFrameworksVersionPasses() {
        NdkVersionCheck.check(buildFile, "30.0.16248370");
    }

    @Test
    public void anotherVersionFails() {
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> NdkVersionCheck.check(buildFile, "28.2.13676358"));
        assertEquals(
                "framebind-app: /a/app/build.gradle.kts: ndkVersion: the framework builds with NDK"
                        + " 30.0.16248370",
                failure.getMessage());
    }
}
