package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/**
 * A protection that is on by default and that an app turns off in its Rust code. The code that
 * turns it off also exports a marker function from the app's library; the manifest must then
 * acknowledge it with {@code security.off.<name> = <reason>}, and may carry that key only when
 * the marker is there. Every protection of this kind is one entry of {@link #ALL}, so each one
 * is checked the same way by {@link CheckNativeLibraryTask} and {@link ManifestValidator}.
 *
 * <p>A second kind of {@code security.off.*} key is a manifest-only switch, with no Rust marker,
 * read by a check of the app's resources: {@link NetworkConfigRules#USER_CA_IN_DEBUG}. It is not
 * an entry of {@link #ALL}.
 *
 * @param name the part of the key after {@code security.off.}
 * @param marker the function the library exports when the protection is off
 * @param turnedOffBy the Rust form that turns it off, for the failure message
 * @param lost what the app gives up, for the failure message
 */
record SecurityOptOut(String name, String marker, String turnedOffBy, String lost) {
    /** The prefix of the keys that acknowledge a protection turned off. */
    static final String KEY_PREFIX = "security.off.";

    /** Every protection of this kind. */
    static final List<SecurityOptOut> ALL =
            List.of(
                    new SecurityOptOut(
                            "zero-on-free",
                            "__framebind_zero_on_free_off",
                            "framebind_android::app!(.., zero_on_free = off)",
                            "freed memory is not zeroed"));

    /**
     * The manifest key that acknowledges this protection turned off.
     *
     * @return {@code security.off.<name>}
     */
    String key() {
        return KEY_PREFIX + name;
    }

    /**
     * Whether {@code key} acknowledges one of {@link #ALL}.
     *
     * @param key a manifest key
     * @return whether it is a known {@code security.off.*} key
     */
    static boolean isKnownKey(String key) {
        return ALL.stream().anyMatch(optOut -> optOut.key().equals(key));
    }

    /**
     * One failure per protection whose marker and key disagree for one library: the marker
     * without the key, or the key without the marker. Each names the key, never its value.
     *
     * @param manifest the app's manifest, named in each message
     * @param shownLibrary the library's path, already printable
     * @param nmOutput the output of {@code llvm-nm -D --defined-only} for the library
     * @param acknowledged the {@code security.off.*} keys the manifest carries
     * @return the messages, empty when every marker and key agree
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
