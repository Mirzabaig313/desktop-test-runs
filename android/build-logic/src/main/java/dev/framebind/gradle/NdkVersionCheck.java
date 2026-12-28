package dev.framebind.gradle;

import java.io.File;
import org.gradle.api.GradleException;

/**
 * Refuses another {@code ndkVersion} than the one that builds the Rust library, since the Android
 * plugin strips the packaged libraries with it.
 */
final class NdkVersionCheck {
    private NdkVersionCheck() {}

    static void check(File buildFile, String ndkVersion) {
        if (!FramebindAppPlugin.NDK_VERSION.equals(ndkVersion)) {
            throw new GradleException(
                    FailureMessage.of(
                            buildFile,
                            "ndkVersion",
                            "the framework builds with NDK " + FramebindAppPlugin.NDK_VERSION));
        }
    }
}
