package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.util.List;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeMap;
import org.junit.Test;

/**
 * A protection an app turns off in its Rust code must be acknowledged in its manifest, and only
 * then: the marker {@code app!} exports against the {@code security.off.<name>} key, in the four
 * combinations, and the key's own checks. No Gradle run.
 */
public class SecurityOptOutRulesTest {
    private static final File MANIFEST = new File("/a/app/framebind-app.properties");
    private static final String LIBRARY = "/a/libs/arm64-v8a/libapp.so";
    private static final String KEY = "security.off.zero-on-free";
    private static final String MARKER = "__framebind_zero_on_free_off";
    private static final String ENTRY =
            "0000000000001000 T Java_dev_framebind_host_RustBridge_nativeCreate\n";

    private static List<String> problems(String nmOutput, Set<String> acknowledged) {
        return SecurityOptOut.problems(MANIFEST, LIBRARY, nmOutput, acknowledged);
    }

    @Test
    public void theZeroOnFreeOptOutHasTheKeyAndMarkerAppExports() {
        SecurityOptOut zeroOnFree = SecurityOptOut.ALL.get(0);
        assertEquals(KEY, zeroOnFree.key());
        assertEquals(MARKER, zeroOnFree.marker());
    }

    @Test
    public void theMarkerWithTheKeyPasses() {
        assertEquals(
                List.of(), problems(ENTRY + "0000000000002000 T " + MARKER + "\n", Set.of(KEY)));
    }

    @Test
    public void theMarkerWithoutTheKeyFails() {
        assertEquals(
                List.of(
                        FailureMessage.of(
                                MANIFEST,
                                KEY,
                                LIBRARY
                                        + " is built with framebind_android::app!(..,"
                                        + " zero_on_free = off), so freed memory is not zeroed;"
                                        + " set this key to the reason to acknowledge it")),
                problems(ENTRY + "0000000000002000 T " + MARKER + "\n", Set.of()));
    }

    @Test
    public void theKeyWithoutTheMarkerFails() {
        assertEquals(
                List.of(
                        FailureMessage.of(
                                MANIFEST,
                                KEY,
                                LIBRARY
                                        + " is not built with framebind_android::app!(..,"
                                        + " zero_on_free = off); remove the key")),
                problems(ENTRY, Set.of(KEY)));
    }

    @Test
    public void neitherTheMarkerNorTheKeyPasses() {
        assertEquals(List.of(), problems(ENTRY, Set.of()));
    }

    @Test
    public void aMarkerThatIsNotAWholeFunctionSymbolIsNotIt() {
        for (String line :
                List.of(
                        "0000000000002000 D " + MARKER,
                        "0000000000002000 T " + MARKER + "_x",
                        "0000000000002000 T x" + MARKER)) {
            assertEquals(line, 1, problems(ENTRY + line + "\n", Set.of(KEY)).size());
        }
    }

    @Test
    public void theKeyNeedsAReasonWithoutControlCharactersAndOfBoundedLength() {
        assertEquals(List.of(), keyProblems("tested allocator wipes on free itself"));
        assertEquals(
                List.of(FailureMessage.of(MANIFEST, KEY, "the value is empty")), keyProblems(""));
        assertEquals(
                List.of(FailureMessage.of(MANIFEST, KEY, "the value holds a control character")),
                keyProblems("a\u0007b"));
        assertEquals(
                List.of(
                        FailureMessage.of(
                                MANIFEST,
                                KEY,
                                "the value is longer than "
                                        + ManifestValidator.MAX_SECURITY_REASON
                                        + " characters")),
                keyProblems("x".repeat(ManifestValidator.MAX_SECURITY_REASON + 1)));
    }

    @Test
    public void anUnknownSecurityOffKeyFails() {
        SortedMap<String, String> values = new TreeMap<>();
        values.put("security.off.something-else", "a reason");
        List<String> problems = ManifestValidator.validate(MANIFEST, values);
        assertTrue(
                problems.toString(),
                problems.contains(
                        FailureMessage.of(MANIFEST, "security.off.something-else", "unknown key")));
    }

    @Test
    public void theManifestOnlyUserCaKeyIsKnown() {
        String key = NetworkConfigRules.USER_CA_IN_DEBUG;
        assertEquals("security.off.user-ca-in-debug", key);
        assertEquals(List.of(), keyProblems(key, "a proxy reads the debug build's traffic"));
        assertEquals(
                List.of(FailureMessage.of(MANIFEST, key, "the value holds a control character")),
                keyProblems(key, "a\u0007b"));
    }

    /** The validator's failures for the key alone; the required keys' failures are left out. */
    private static List<String> keyProblems(String reason) {
        return keyProblems(KEY, reason);
    }

    /** The validator's failures for {@code key} alone. */
    private static List<String> keyProblems(String key, String reason) {
        SortedMap<String, String> values = new TreeMap<>();
        values.put(key, reason);
        return ManifestValidator.validate(MANIFEST, values).stream()
                .filter(problem -> problem.contains(": " + key + ": "))
                .toList();
    }
}
