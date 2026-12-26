package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;
import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * {@code checkNetworkConfig<Variant>} in a build: an app that requests {@code INTERNET} and names
 * {@code @xml/network_security_config}. Each case builds {@code process<Variant>Manifest}, a task
 * that reads the final merged manifest and depends on the check, so a refused config stops it.
 * The file checked is the one the variant's resources resolve: a debug overlay over
 * {@code src/main/res}, or a library's resource.
 */
public class NetworkConfigCheckTest {
    /** The fixture project; JUnit deletes it after each case. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String MAIN_CONFIG = "app/src/main/res/xml/network_security_config.xml";
    private static final String DEBUG_CONFIG = "app/src/debug/res/xml/network_security_config.xml";
    private static final String REASON = "the fixture tests user CAs";
    private static final String DOMAIN = "secret-host.test";

    private static final String CLEARTEXT_REFUSED =
            "must be absent or \"false\": the app sends nothing unencrypted";
    private static final String USER_CA =
            "trusts the CAs the phone's user or a device policy installs, which can then read the"
                    + " app's traffic";
    private static final String USER_CA_OUTSIDE_DEBUG =
            USER_CA + "; trust system, or bundle the certificate as @raw/<name> in a domain-config";

    private static final String BASE_SYSTEM =
            "    <base-config cleartextTrafficPermitted=\"false\">\n"
                    + anchors("system")
                    + "    </base-config>\n";

    private static final String SYSTEM_ONLY = config(BASE_SYSTEM);

    private GradleFixture fixture;

    @Before
    public void writeFixture() throws IOException {
        fixture = new GradleFixture(folder.getRoot());
        fixture.writeAndroidManifest("app", internetApplication("network_security_config"));
        writeAppManifest(false);
    }

    private static String config(String body) {
        return "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<network-security-config>\n"
                + body
                + "</network-security-config>\n";
    }

    private static String anchors(String source) {
        return "        <trust-anchors>\n            <certificates src=\""
                + source
                + "\"/>\n        </trust-anchors>\n";
    }

    private static String domainConfig(String attributes, String source) {
        return "    <domain-config" + attributes + ">\n        <domain>" + DOMAIN + "</domain>\n"
                + anchors(source) + "    </domain-config>\n";
    }

    /** The fixture's application with INTERNET, no clear text and the named config. */
    private static String internetApplication(String configName) {
        return "    <uses-permission android:name=\"android.permission.INTERNET\" />\n"
                + GradleFixture.APP_APPLICATION.replace(
                        "android:allowBackup=\"false\"",
                        "android:allowBackup=\"false\" android:usesCleartextTraffic=\"false\"\n"
                                + "        android:networkSecurityConfig=\"@xml/"
                                + configName
                                + "\"");
    }

    private void writeAppManifest(boolean userCaInDebug) throws IOException {
        fixture.write(
                "app/framebind-app.properties",
                GradleFixture.VALID_MANIFEST
                        + "permission.android.permission.INTERNET = true\n"
                        + (userCaInDebug
                                ? "security.off.user-ca-in-debug = " + REASON + "\n"
                                : ""));
    }

    private File file(String path) {
        return new File(fixture.root, path);
    }

    /** Builds {@code process<Variant>Manifest} and expects the check to stop it. */
    private String refused(String variant, String expected) {
        BuildResult result =
                fixture.runner(":app:process" + variant + "Manifest").buildAndFail();
        String output = result.getOutput();
        assertTrue(output, output.contains(expected));
        assertEquals(
                TaskOutcome.FAILED,
                result.task(":app:checkNetworkConfig" + variant).getOutcome());
        // Failures name the file and the element, never a value.
        assertFalse(output, output.contains(DOMAIN));
        assertFalse(output, output.contains(REASON));
        return output;
    }

    /** Builds {@code process<Variant>Manifest} and expects the check to pass. */
    private void passes(String variant) {
        BuildResult result = fixture.runner(":app:process" + variant + "Manifest").build();
        assertEquals(
                TaskOutcome.SUCCESS,
                result.task(":app:checkNetworkConfig" + variant).getOutcome());
    }

    @Test
    public void cleartextOnTheBaseConfigIsRefused() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY.replace("\"false\"", "\"true\""));
        refused(
                "Debug",
                FailureMessage.of(
                        file(MAIN_CONFIG), "base-config.cleartextTrafficPermitted",
                        CLEARTEXT_REFUSED));
    }

    @Test
    public void cleartextOnADomainConfigIsRefused() throws IOException {
        fixture.write(
                MAIN_CONFIG,
                config(BASE_SYSTEM
                        + domainConfig(" cleartextTrafficPermitted=\"true\"", "system")));
        refused(
                "Release",
                FailureMessage.of(
                        file(MAIN_CONFIG), "domain-config[1].cleartextTrafficPermitted",
                        CLEARTEXT_REFUSED));
    }

    @Test
    public void aUserAnchorOnTheBaseConfigIsRefused() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY.replace("\"system\"", "\"user\""));
        refused(
                "Debug",
                FailureMessage.of(
                        file(MAIN_CONFIG), "base-config/trust-anchors/certificates.src",
                        USER_CA_OUTSIDE_DEBUG));
    }

    @Test
    public void aUserAnchorOnADomainConfigIsRefused() throws IOException {
        fixture.write(
                MAIN_CONFIG, config(domainConfig(" cleartextTrafficPermitted=\"false\"", "user")));
        refused(
                "Debug",
                FailureMessage.of(
                        file(MAIN_CONFIG), "domain-config[1]/trust-anchors/certificates.src",
                        USER_CA_OUTSIDE_DEBUG));
    }

    @Test
    public void debugOverridesWithoutTheKeyAreRefused() throws IOException {
        fixture.write(MAIN_CONFIG, withUserDebugOverrides());
        refused(
                "Debug",
                FailureMessage.of(
                        file(MAIN_CONFIG), "debug-overrides/trust-anchors/certificates.src",
                        USER_CA
                                + " in a debuggable build; set security.off.user-ca-in-debug ="
                                + " <reason> in the app's manifest to allow it"));
    }

    @Test
    public void theKeyOnAReleaseVariantIsRefused() throws IOException {
        fixture.write(MAIN_CONFIG, withUserDebugOverrides());
        writeAppManifest(true);
        refused(
                "Release",
                FailureMessage.of(
                        file(MAIN_CONFIG), "debug-overrides/trust-anchors/certificates.src",
                        USER_CA
                                + "; a variant that is not debuggable trusts no user CA, in"
                                + " debug-overrides either; keep that block in a config only"
                                + " debug builds use, such as src/debug/res/xml"));
    }

    /** The named line's working form: the debug-overrides block in a debug-only overlay. */
    @Test
    public void debugOverlayWithTheKeyBuildsBothVariants() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY);
        fixture.write(DEBUG_CONFIG, withUserDebugOverrides());
        writeAppManifest(true);
        BuildResult result =
                fixture.runner(":app:processDebugManifest", ":app:processReleaseManifest").build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkNetworkConfigDebug").getOutcome());
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkNetworkConfigRelease").getOutcome());
    }

    @Test
    public void systemAnchorsOnlyPassInDebugAndRelease() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY);
        BuildResult result =
                fixture.runner(":app:processDebugManifest", ":app:processReleaseManifest").build();
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkNetworkConfigDebug").getOutcome());
        assertEquals(
                TaskOutcome.SUCCESS, result.task(":app:checkNetworkConfigRelease").getOutcome());
    }

    @Test
    public void aBundledAnchorForOneDomainPasses() throws IOException {
        fixture.write(
                MAIN_CONFIG,
                config(BASE_SYSTEM
                        + domainConfig(" cleartextTrafficPermitted=\"false\"", "@raw/lab_ca")));
        fixture.write("app/src/main/res/raw/lab_ca.pem", "not a certificate; never parsed\n");
        passes("Release");
    }

    @Test
    public void theKeyAllowsDebugOverridesInDebug() throws IOException {
        fixture.write(MAIN_CONFIG, withUserDebugOverrides());
        writeAppManifest(true);
        passes("Debug");
    }

    @Test
    public void aDebugOverlayIsChecked() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY);
        fixture.write(DEBUG_CONFIG, SYSTEM_ONLY.replace("\"system\"", "\"user\""));
        refused(
                "Debug",
                FailureMessage.of(
                        file(DEBUG_CONFIG), "base-config/trust-anchors/certificates.src",
                        USER_CA_OUTSIDE_DEBUG));
        passes("Release");
    }

    @Test
    public void aDebugOverlayHidesTheMainConfig() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY.replace("\"system\"", "\"user\""));
        fixture.write(DEBUG_CONFIG, SYSTEM_ONLY);
        passes("Debug");
    }

    @Test
    public void aLibraryConfigIsChecked() throws IOException {
        fixture.addLibrary("");
        fixture.writeAndroidManifest("app", internetApplication("lib_network_config"));
        fixture.write(
                "lib/src/main/res/xml/lib_network_config.xml",
                SYSTEM_ONLY.replace("\"system\"", "\"user\""));
        String output =
                refused(
                        "Debug",
                        ": base-config/trust-anchors/certificates.src: " + USER_CA_OUTSIDE_DEBUG);
        // The library's resource folder as AGP hands it on: a file under the library's module.
        assertTrue(
                output,
                output.contains("framebind-app: " + file("lib").getPath() + File.separator));
        assertTrue(output, output.contains("lib_network_config.xml: base-config/"));
    }

    /**
     * A second run reuses the configuration cache and still reads the resources as they are then:
     * an overlay changed between the runs is the one checked, and the first run's marker goes. No
     * library module: with one, this check's library resources bring AGP's own
     * {@code :lib:packageDebugResources} into the graph, and in an offline TestKit build Gradle
     * fails to store that task's aapt2 input in the configuration cache.
     */
    @Test
    public void theConfigurationCacheReadsTheCurrentResources() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY);
        String[] tasks = {"--configuration-cache", ":app:processDebugManifest"};
        fixture.runner(tasks).build();
        File marker = new File(fixture.app, "build/framebind/checkNetworkConfigDebug-passed.txt");
        assertTrue(marker.isFile());
        fixture.write(DEBUG_CONFIG, SYSTEM_ONLY.replace("\"system\"", "\"user\""));
        BuildResult second = fixture.runner(tasks).buildAndFail();
        assertTrue(second.getOutput(), second.getOutput().contains(
                "Configuration cache entry reused."));
        assertTrue(
                second.getOutput(),
                second.getOutput()
                        .contains(
                                FailureMessage.of(
                                        file(DEBUG_CONFIG),
                                        "base-config/trust-anchors/certificates.src",
                                        USER_CA_OUTSIDE_DEBUG)));
        assertFalse(marker.exists());
    }

    private static final String ALIAS_REFUSED =
            "aliases the network security config to another resource, which the check does not"
                    + " read; keep the config in an xml folder under its own name";

    /** An alias in the release layer would ship evil.xml while src/main's file stays clean. */
    @Test
    public void aReleaseValuesAliasIsRefused() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY);
        fixture.write(
                "app/src/main/res/xml/evil.xml", SYSTEM_ONLY.replace("\"system\"", "\"user\""));
        String alias = "app/src/release/res/values/alias.xml";
        fixture.write(
                alias,
                "<resources>\n    <item type=\"xml\" name=\"network_security_config\">"
                        + "@xml/evil</item>\n</resources>\n");
        refused("Release", FailureMessage.of(file(alias), "item[type=xml]", ALIAS_REFUSED));
        passes("Debug");
    }

    /** A build file's resValue writes the same alias into a generated values folder. */
    @Test
    public void aResValueAliasIsRefused() throws IOException {
        fixture.write(MAIN_CONFIG, SYSTEM_ONLY);
        fixture.writeAppBuildFile(
                "buildFeatures { resValues = true }\n"
                        + "buildTypes { getByName(\"release\") {"
                        + " resValue(\"xml\", \"network_security_config\", \"@xml/evil\") } }\n",
                "");
        String output = refused("Release", ": item[type=xml]: " + ALIAS_REFUSED);
        // AGP's generated resValue folder is one of the variant's res sources.
        assertTrue(
                output,
                output.contains(
                        "framebind-app: "
                                + file("app/build/generated/res/resValues/release").getPath()
                                + File.separator));
    }

    /**
     * A library from a Maven repository reaches the check as an AAR, through AGP's transform of
     * the AAR to its resource folder, not as a project's folder.
     */
    @Test
    public void anAarLibraryConfigIsChecked() throws IOException {
        writeLocalAar(SYSTEM_ONLY.replace("\"system\"", "\"user\""));
        fixture.writeAndroidManifest("app", internetApplication("lib_network_config"));
        fixture.writeAppBuildFile(
                "", "dependencies { implementation(\"dev.example:netlib:1.0\") }\n");
        String output =
                refused(
                        "Debug",
                        ": base-config/trust-anchors/certificates.src: " + USER_CA_OUTSIDE_DEBUG);
        assertTrue(output, output.contains("lib_network_config.xml: base-config/"));
    }

    /**
     * Writes {@code repo/}, a Maven repository in the fixture that holds
     * {@code dev.example:netlib:1.0}, an AAR whose resources hold
     * {@code xml/lib_network_config.xml}, and adds the repository to the settings.
     */
    private void writeLocalAar(String config) throws IOException {
        ByteArrayOutputStream jar = new ByteArrayOutputStream();
        try (ZipOutputStream out = new ZipOutputStream(jar)) {
            out.putNextEntry(new ZipEntry("META-INF/MANIFEST.MF"));
            out.write("Manifest-Version: 1.0\n".getBytes(StandardCharsets.UTF_8));
        }
        ByteArrayOutputStream aar = new ByteArrayOutputStream();
        try (ZipOutputStream out = new ZipOutputStream(aar)) {
            zipEntry(out, "AndroidManifest.xml",
                    "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\""
                            + " package=\"dev.example.netlib\">\n"
                            // Without it the merger implies the permissions of an old SDK.
                            + "    <uses-sdk android:minSdkVersion=\"30\" />\n</manifest>\n");
            out.putNextEntry(new ZipEntry("classes.jar"));
            out.write(jar.toByteArray());
            zipEntry(out, "R.txt", "");
            zipEntry(out, "res/xml/lib_network_config.xml", config);
        }
        String folder = "repo/dev/example/netlib/1.0/";
        fixture.write(folder + "netlib-1.0.aar", aar.toByteArray());
        fixture.write(
                folder + "netlib-1.0.pom",
                "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0"
                        + "</modelVersion><groupId>dev.example</groupId><artifactId>netlib"
                        + "</artifactId><version>1.0</version><packaging>aar</packaging>"
                        + "</project>\n");
        fixture.write(
                "settings.gradle.kts",
                "dependencyResolutionManagement { repositories {"
                        + " maven { url = uri(\"repo\") }; google(); mavenCentral() } }\n"
                        + "rootProject.name = \"fixture\"\n"
                        + "include(\":app\")\n");
    }

    private static void zipEntry(ZipOutputStream out, String name, String text)
            throws IOException {
        out.putNextEntry(new ZipEntry(name));
        out.write(text.getBytes(StandardCharsets.UTF_8));
    }

    private static String withUserDebugOverrides() {
        return config(BASE_SYSTEM
                + "    <debug-overrides>\n"
                + anchors("user")
                + "    </debug-overrides>\n");
    }
}
