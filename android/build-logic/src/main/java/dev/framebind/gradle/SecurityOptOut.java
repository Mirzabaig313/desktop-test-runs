package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/**
 * A protection that an app can turn off in its Rust code, which then exports a marker function. The
 * manifest has to have {@code security.off.<name> = <reason>} exactly when the marker is there.
 *
 * <p>{@link NetworkConfigRules#USER_CA_IN_DEBUG} is a {@code security.off.*} key without a marker
 * and not listed here.
 *
 * @param name the part of the key after {@code security.off.}
 * @param marker the function that the library exports when the protection is off
 * @param turnedOffBy the Rust code that turns it off, for the message
 * @param lost what the app gives up, for the message
 */
record SecurityOptOut(String name, String marker, String turnedOffBy, String lost) {
    static final String KEY_PREFIX = "security.off.";

    static final List<SecurityOptOut> ALL =
            List.of(
                    new SecurityOptOut(
                            "zero-on-free",
                            "__framebind_zero_on_free_off",
                            "framebind_android::app!(.., zero_on_free = off)",
                            "freed memory is not zeroed"));

    /** The manifest's key for this protection. */
    String key() {
        return KEY_PREFIX + name;
    }

    static boolean isKnownKey(String key) {
        return ALL.stream().anyMatch(optOut -> optOut.key().equals(key));
    }

    /**
     * One message for each protection where the library and the manifest disagree. It names the
     * key, never its value.
     *
     * @param manifest the app's manifest, named in each message
     * @param shownLibrary the library's path, already printable
     * @param nmOutput what {@code llvm-nm -D --defined-only} printed for the library
     * @param acknowledged the {@code security.off.*} keys in the manifest
     */
    static List<String> problems(
            File manifest, String shownLibrary, String nmOutput, Set<String> acknowledged) {
        List<String> problems = new ArrayList<>();
        for (SecurityOptOut optOut : ALL) {
            boolean marked = CheckNativeLibraryTask.exportsFunction(nmOutput, optOut.marker());
            boolean keyed = acknowledged.contains(optOut.key());
            if (marked && !keyed) {
                problems.add(
                        FailureMessage.of(
                                manifest,
                                optOut.key(),
                                shownLibrary
                                        + " is built with "
                                        + optOut.turnedOffBy()
                                        + ", so "
                                        + optOut.lost()
                                        + "; set this key to the reason to acknowledge it"));
            } else if (keyed && !marked) {
                problems.add(
                        FailureMessage.of(
                                manifest,
                                optOut.key(),
                                shownLibrary
                                        + " is not built with "
                                        + optOut.turnedOffBy()
                                        + "; remove the key"));
            }
        }
        return problems;
    }
}
