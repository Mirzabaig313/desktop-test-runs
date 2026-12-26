package dev.framebind.gradle;

import java.io.File;
import org.gradle.api.GradleException;

/**
 * Fails a module that sets an {@code ndkVersion} other than the framework's. AGP strips the
 * packaged libraries with that NDK, and the Rust library is built with the framework's.
 */
final class NdkVersionCheck {
    private NdkVersionCheck() {}

    /**
     * Passes when {@code ndkVersion} is {@link FramebindAppPlugin#NDK_VERSION}.
     *
     * @param buildFile the module's build file, named in the failure
     * @param ndkVersion the module's {@code android.ndkVersion} once its build file has run
     * @throws GradleException when the version differs
     */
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
