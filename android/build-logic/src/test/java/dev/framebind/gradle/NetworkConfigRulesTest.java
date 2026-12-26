package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import org.gradle.api.GradleException;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * {@link NetworkConfigRules} on configs and resource folders in a temporary folder: each rule's
 * refusal, the forms that pass, the safe parse, and which file of the variant's resources is
 * checked. The TestKit cases of {@link NetworkConfigCheckTest} run the same rules in a build.
 */
public class NetworkConfigRulesTest {
    /** The configs and resource folders; JUnit deletes them after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String CLEARTEXT_REFUSED =
            "must be absent or \"false\": the app sends nothing unencrypted";
    private static final String USER_CA =
            "trusts the CAs the phone's user or a device policy installs, which can then read the"
                    + " app's traffic";
    private static final String USER_CA_OUTSIDE_DEBUG =
            USER_CA + "; trust system, or bundle the certificate as @raw/<name> in a domain-config";
    private static final String USER_CA_IN_RELEASE =
            USER_CA + "; a variant that is not debuggable trusts no user CA, in debug-overrides"
                    + " either; keep that block in a config only debug builds use, such as"
                    + " src/debug/res/xml";
    private static final String USER_CA_WITHOUT_KEY =
            USER_CA
                    + " in a debuggable build; set security.off.user-ca-in-debug = <reason> in the"
                    + " app's manifest to allow it";
    private static final String UNKNOWN_SOURCE =
            "must be system or a bundled certificate as @raw/<name>";
    private static final String NOT_PARSED =
            "cannot be parsed (a DOCTYPE or malformed XML is refused)";
    private static final String BAD_REFERENCE =
            "must name an XML resource as @xml/<name>, the name a lower-case letter followed by"
                    + " lower-case letters, digits or underscores";

    private static final String BASE_SYSTEM =
            "<base-config cleartextTrafficPermitted=\"false\"><trust-anchors>"
                    + "<certificates src=\"system\"/></trust-anchors></base-config>";

    private static String config(String body) {
        return "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<network-security-config>"
                + body
                + "</network-security-config>\n";
    }

    private static String anchors(String source) {
        return "<trust-anchors><certificates src=\"" + source + "\"/></trust-anchors>";
    }

    private File write(String path, String text) throws IOException {
        File file = new File(folder.getRoot(), path);
        Files.createDirectories(file.getParentFile().toPath());
        Files.writeString(file.toPath(), text);
        return file;
    }

    private List<String> problems(String body, boolean debuggable, boolean key) throws IOException {
        return NetworkConfigRules.problems(write("c.xml", config(body)), debuggable, key);
    }

    private File configFile() {
        return new File(folder.getRoot(), "c.xml");
    }

    private String failure(String key, String what) {
        return FailureMessage.of(configFile(), key, what);
    }

    @Test
    public void systemAnchorsOnlyPassInEveryVariant() throws IOException {
        assertEquals(List.of(), problems(BASE_SYSTEM, true, false));
        assertEquals(List.of(), problems(BASE_SYSTEM, false, false));
    }

    @Test
    public void bundledAnchorsPassWhereverTheyAre() throws IOException {
        String body =
                "<base-config>" + anchors("@raw/base_ca") + "</base-config>"
                        + "<domain-config><domain>a.test</domain>" + anchors("@raw/lab_ca")
                        + "</domain-config>"
                        + "<debug-overrides>" + anchors("@raw/debug_ca") + "</debug-overrides>";
        assertEquals(List.of(), problems(body, false, false));
    }

    @Test
    public void cleartextOtherThanFalseIsRefusedOnTheBase() throws IOException {
        for (String value : List.of("true", "True", " false", "1", "")) {
            assertEquals(
                    value,
                    List.of(failure("base-config.cleartextTrafficPermitted", CLEARTEXT_REFUSED)),
                    problems("<base-config cleartextTrafficPermitted=\"" + value + "\"/>", true,
                            false));
        }
    }

    @Test
    public void cleartextOnANestedDomainConfigIsRefused() throws IOException {
        String body =
                BASE_SYSTEM
                        + "<domain-config><domain>secret-one.test</domain>"
                        + "<domain-config cleartextTrafficPermitted=\"true\">"
                        + "<domain>secret-two.test</domain></domain-config></domain-config>";
        List<String> problems = problems(body, true, false);
        assertEquals(
                List.of(failure("domain-config[2].cleartextTrafficPermitted", CLEARTEXT_REFUSED)),
                problems);
        // A domain name is a value: no message shows it.
        assertFalse(problems.toString(), problems.toString().contains("secret"));
    }

    @Test
    public void userAnchorsAreRefusedOnBaseAndDomain() throws IOException {
        String body =
                "<base-config>" + anchors("user") + "</base-config>"
                        + "<domain-config><domain>a.test</domain>" + anchors("user")
                        + "</domain-config>";
        assertEquals(
                List.of(
                        failure("base-config/trust-anchors/certificates.src",
                                USER_CA_OUTSIDE_DEBUG),
                        failure("domain-config[1]/trust-anchors/certificates.src",
                                USER_CA_OUTSIDE_DEBUG)),
                problems(body, true, true));
    }

    @Test
    public void debugOverrideUserAnchorsNeedDebugAndTheKey() throws IOException {
        String body = BASE_SYSTEM + "<debug-overrides>" + anchors("user") + "</debug-overrides>";
        String key = "debug-overrides/trust-anchors/certificates.src";
        assertEquals(List.of(), problems(body, true, true));
        assertEquals(List.of(failure(key, USER_CA_WITHOUT_KEY)), problems(body, true, false));
        assertEquals(List.of(failure(key, USER_CA_IN_RELEASE)), problems(body, false, true));
        assertEquals(List.of(failure(key, USER_CA_IN_RELEASE)), problems(body, false, false));
    }

    @Test
    public void anUnknownOrMissingSourceIsRefused() throws IOException {
        String key = "base-config/trust-anchors/certificates.src";
        for (String source : List.of("User", "SYSTEM", "@xml/ca", "")) {
            assertEquals(
                    source,
                    List.of(failure(key, UNKNOWN_SOURCE)),
                    problems("<base-config>" + anchors(source) + "</base-config>", true, true));
        }
        assertEquals(
                List.of(
                        failure(key,
                                "is missing; name system or a bundled certificate as"
                                        + " @raw/<name>")),
                problems("<base-config><trust-anchors><certificates/></trust-anchors>"
                        + "</base-config>", true, true));
    }

    @Test
    public void aNamespacedAttributeIsReadAsItsPlainName() throws IOException {
        String body =
                "<base-config xmlns:x=\"urn:x\" x:cleartextTrafficPermitted=\"true\">"
                        + "<trust-anchors><certificates xmlns:src=\"urn:y\" x:src=\"user\"/>"
                        + "</trust-anchors></base-config>";
        assertEquals(
                List.of(
                        failure("base-config.cleartextTrafficPermitted", CLEARTEXT_REFUSED),
                        failure("base-config/trust-anchors/certificates.src",
                                USER_CA_OUTSIDE_DEBUG)),
                problems(body, true, true));
    }

    @Test
    public void aNamespacedElementOrAnotherRootIsRefused() throws IOException {
        File namespaced =
                write("n.xml", config("<x:base-config xmlns:x=\"urn:x\"" + "/>"));
        assertEquals(
                List.of(SafeXml.namespacedElementsProblem(namespaced, SafeXml.parse(namespaced),
                        "")),
                NetworkConfigRules.problems(namespaced, true, false));
        File other = write("o.xml", "<resources>" + BASE_SYSTEM + "</resources>");
        assertEquals(
                List.of(FailureMessage.of(other, "network-security-config",
                        "is not the root element, so the file is not a network security config")),
                NetworkConfigRules.problems(other, true, false));
    }

    @Test
    public void aDoctypeEntityOrBadXmlIsRefused() throws IOException {
        File secret = write("secret.txt", "secret-file-content");
        List<String> texts =
                List.of(
                        "<!DOCTYPE network-security-config>" + config(BASE_SYSTEM),
                        "<!DOCTYPE n [<!ENTITY e SYSTEM \"" + secret.toURI() + "\">]>"
                                + "<network-security-config><domain-config><domain>&e;"
                                + "</domain></domain-config></network-security-config>",
                        "<network-security-config><base-config>");
        for (String text : texts) {
            File file = write("p.xml", text);
            GradleException failure =
                    assertThrows(
                            GradleException.class,
                            () -> NetworkConfigRules.problems(file, true, false));
            assertEquals(
                    FailureMessage.of(file, "network-security-config", NOT_PARSED),
                    failure.getMessage());
            assertFalse(failure.getMessage().contains("secret-file-content"));
        }
    }

    private File manifest(String application) throws IOException {
        return manifest("<uses-sdk android:minSdkVersion=\"30\" android:targetSdkVersion=\"36\"/>",
                application);
    }

    private File manifest(String usesSdk, String application) throws IOException {
        return write(
                "AndroidManifest.xml",
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">"
                        + usesSdk
                        + application
                        + "</manifest>");
    }

    private File named(String reference) throws IOException {
        return manifest("<application android:networkSecurityConfig=\"" + reference + "\"/>");
    }

    @Test
    public void noNamedConfigIsNothingToCheck() throws IOException {
        assertEquals(
                List.of(),
                NetworkConfigRules.variantProblems(
                        manifest("<application/>"), List.of(), List.of(), false, false));
    }

    @Test
    public void nonXmlReferencesAreRefused() throws IOException {
        File res = write("res/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        for (String reference :
                List.of("@raw/n", "@xml/../n", "@xml/N", "@dev.x:xml/n", "${config}", "n")) {
            File manifest = named(reference);
            assertEquals(
                    reference,
                    List.of(FailureMessage.of(manifest, NetworkConfigRules.CONFIG_ATTRIBUTE,
                            BAD_REFERENCE)),
                    NetworkConfigRules.variantProblems(
                            manifest, List.of(res), List.of(), true, false));
        }
    }

    @Test
    public void aConfigNoFolderHoldsIsRefused() throws IOException {
        File manifest = named("@xml/missing");
        assertEquals(
                List.of(
                        FailureMessage.of(
                                manifest,
                                NetworkConfigRules.CONFIG_ATTRIBUTE,
                                "names an XML resource that no xml folder of the app's or its"
                                        + " libraries' resources holds")),
                NetworkConfigRules.variantProblems(
                        manifest, List.of(folder.getRoot()), List.of(), true, false));
    }

    @Test
    public void aHigherLayerHidesALowerOne() throws IOException {
        File debug = write("debug/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        File main =
                write("main/xml/n.xml",
                                config("<base-config>" + anchors("user") + "</base-config>"))
                        .getParentFile()
                        .getParentFile();
        File manifest = named("@xml/n");
        assertEquals(
                List.of(),
                NetworkConfigRules.variantProblems(
                        manifest, List.of(debug, main), List.of(), true, false));
        assertEquals(
                1,
                NetworkConfigRules.variantProblems(
                        manifest, List.of(main, debug), List.of(), true, false).size());
    }

    @Test
    public void everyQualifiedFolderIsChecked() throws IOException {
        File debug = write("debug/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        File main = new File(folder.getRoot(), "main");
        write("main/xml/n.xml", config(BASE_SYSTEM));
        File qualified =
                write("main/xml-v31/n.xml",
                        config("<base-config>" + anchors("user") + "</base-config>"));
        File missing = new File(folder.getRoot(), "generated-not-written");
        assertEquals(
                List.of(new File(debug, "xml/n.xml"), qualified),
                NetworkConfigRules.configFiles("n", List.of(missing, debug, main), List.of()));
        assertEquals(
                List.of(FailureMessage.of(qualified, "base-config/trust-anchors/certificates.src",
                        USER_CA_OUTSIDE_DEBUG)),
                NetworkConfigRules.variantProblems(
                        named("@xml/n"), List.of(debug, main), List.of(), true, false));
    }

    @Test
    public void aLibraryFileCountsWhereTheAppHasNone() throws IOException {
        File app = write("app/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        File one = new File(folder.getRoot(), "one");
        File hidden = write("one/xml/n.xml", config("<base-config>" + anchors("user")
                + "</base-config>"));
        File shown = write("two/xml-night/n.xml", config(BASE_SYSTEM));
        File two = new File(folder.getRoot(), "two");
        List<File> files = NetworkConfigRules.configFiles("n", List.of(app), List.of(one, two));
        assertEquals(List.of(new File(app, "xml/n.xml"), shown), files);
        assertFalse(files.contains(hidden));
        assertEquals(
                List.of(hidden, shown),
                NetworkConfigRules.configFiles("n", List.of(), List.of(one, two)));
    }

    private static final String ALIAS_REFUSED =
            "aliases the network security config to another resource, which the check does not"
                    + " read; keep the config in an xml folder under its own name";

    private static String values(String body) {
        return "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>" + body + "</resources>\n";
    }

    @Test
    public void aLibraryValuesAliasIsRefused() throws IOException {
        File app = write("app/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        File alias =
                write("lib/values/values.xml",
                        values("<string name=\"n\">text</string>"
                                + "<item type=\"xml\" name=\"n\">@xml/evil</item>"));
        File library = alias.getParentFile().getParentFile();
        write("lib/xml/evil.xml", config("<base-config>" + anchors("user") + "</base-config>"));
        assertEquals(
                List.of(FailureMessage.of(alias, "item[type=xml]", ALIAS_REFUSED)),
                NetworkConfigRules.variantProblems(
                        named("@xml/n"), List.of(app), List.of(library), false, false));
    }

    @Test
    public void appLayerAliasesInEveryFormAreRefused() throws IOException {
        File app = write("app/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        File release = new File(folder.getRoot(), "release");
        List<String> forms =
                List.of(
                        "<item type=\"xml\" name=\"n\">@xml/evil</item>",
                        "<item name=\"n\" x:type=\"xml\" xmlns:x=\"urn:x\">@xml/evil</item>",
                        "<xml name=\"n\">@xml/evil</xml>");
        for (String form : forms) {
            File alias = write("release/values-v31/a.xml", values(form));
            assertEquals(
                    form,
                    List.of(FailureMessage.of(alias, "item[type=xml]", ALIAS_REFUSED)),
                    NetworkConfigRules.variantProblems(
                            named("@xml/n"), List.of(release, app), List.of(), false, false));
        }
    }

    @Test
    public void otherValuesOfTheSameNamePass() throws IOException {
        File app = write("app/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        write("app/values/strings.xml",
                values("<string name=\"n\">text</string><item type=\"xml\" name=\"other\">"
                        + "@xml/n</item><style name=\"s\"><item name=\"n\">x</item></style>"));
        assertEquals(
                List.of(),
                NetworkConfigRules.variantProblems(
                        named("@xml/n"), List.of(app), List.of(), false, false));
    }

    @Test
    public void aTargetSdkBelow28IsRefused() throws IOException {
        File app = write("app/xml/n.xml", config(BASE_SYSTEM)).getParentFile().getParentFile();
        String what =
                "must be a whole number of 28 or more (absent, the min SDK counts, and absent"
                        + " too, 1): below 28 the platform allows clear text where a network"
                        + " config leaves it out, and below 24 it trusts user-installed CAs";
        for (String usesSdk :
                List.of(
                        "<uses-sdk android:minSdkVersion=\"24\" android:targetSdkVersion=\"27\"/>",
                        "<uses-sdk android:minSdkVersion=\"27\"/>",
                        "<uses-sdk android:targetSdkVersion=\"Baklava\"/>",
                        "")) {
            File manifest = manifest(usesSdk, "<application/>");
            assertEquals(
                    usesSdk,
                    List.of(FailureMessage.of(manifest, "uses-sdk.android:targetSdkVersion", what)),
                    NetworkConfigRules.variantProblems(manifest, List.of(app), List.of(), true,
                            false));
        }
        for (String usesSdk :
                List.of(
                        "<uses-sdk android:minSdkVersion=\"24\" android:targetSdkVersion=\"28\"/>",
                        "<uses-sdk android:minSdkVersion=\"30\"/>")) {
            assertEquals(
                    usesSdk,
                    List.of(),
                    NetworkConfigRules.variantProblems(
                            manifest(usesSdk, "<application/>"), List.of(app), List.of(), true,
                            false));
        }
    }
}
