package dev.framebind.gradle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;
import org.gradle.api.GradleException;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * Every failure message of a manifest's values, word for word, on manifests written inline. The
 * fixture files of {@link AppManifestTest} cover the cases the plan names; these cover every other
 * branch of the reader.
 */
public class ManifestValuesTest {
    /** The case's root: the Gradle root and the Cargo workspace ({@code ..} from the manifest). */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    private static final String VALID =
            String.join(
                    "\n",
                    "app.android.id = dev.framebind.example",
                    "app.android.project = ..",
                    "app.rust.workspace = ..",
                    "app.rust.crate = example-app-android",
                    "");

    /** What the failure of a malformed {@code plugin.<crate>.module} value says. */
    private static final String MODULE_WHAT =
            "not a Gradle project path such as :plugin-demo or a Maven group:name such as"
                    + " dev.framebind:plugin-https (each part a letter or digit, then letters,"
                    + " digits, dots, dashes or underscores; no version)";

    private File root;
    private File manifest;

    @Before
    public void writeRoot() throws IOException {
        root = folder.getRoot().getCanonicalFile();
        Files.createDirectories(new File(root, "app").toPath());
        Files.writeString(new File(root, "Cargo.toml").toPath(), "");
        Files.writeString(new File(root, "settings.gradle.kts").toPath(), "");
        manifest = new File(root, "app/framebind-app.properties");
    }

    @Test
    public void withoutTheKeysScreenshotsAreAllowedAndNoPermissionIsListed() {
        AppManifest manifest = parse(VALID);
        assertTrue(manifest.allowsScreenshots());
        assertTrue(manifest.getPermissions().isEmpty());
    }

    @Test
    public void emptyValueFails() {
        assertFails(VALID.replace("= example-app-android", "="),
                "app.rust.crate: the value is empty");
    }

    @Test
    public void absolutePathFails() {
        assertFails(
                VALID.replace("app.android.project = ..", "app.android.project = /tmp"),
                "app.android.project: the path must be relative to the manifest's folder");
    }

    @Test
    public void missingFolderFails() {
        assertFails(
                VALID.replace("app.rust.workspace = ..", "app.rust.workspace = ../nowhere"),
                "app.rust.workspace: no such folder");
    }

    @Test
    public void gradleRootWithoutSettingsFails() throws IOException {
        Files.createDirectories(new File(root, "other").toPath());
        assertFails(
                VALID.replace("app.android.project = ..", "app.android.project = ../other"),
                "app.android.project: the folder holds no settings.gradle.kts or settings.gradle");
    }

    @Test
    public void gradleRootWithGroovySettingsPasses() throws IOException {
        Files.createDirectories(new File(root, "other").toPath());
        Files.writeString(new File(root, "other/settings.gradle").toPath(), "");
        parse(VALID.replace("app.android.project = ..", "app.android.project = ../other"));
    }

    @Test
    public void badModuleFails() {
        assertFails(
                VALID + "app.android.module = app\n",
                "app.android.module: not a Gradle project path such as :app");
    }

    @Test
    public void badPluginModuleFails() {
        assertFails(
                VALID + "plugin.example-plugin.module = example\nplugin.example-plugin.class ="
                        + " a.B\n",
                "plugin.example-plugin.module: " + MODULE_WHAT);
    }

    @Test
    public void aMavenCoordinateNamesAModule() {
        parse(pluginEntry("dev.framebind:plugin-https"));
        parse(pluginEntry("my_group-1.x:plugin_A.b-2"));
    }

    @Test
    public void aCoordinateWithAVersionIsRefused() {
        assertModuleRefused("dev.framebind:plugin-https:0.1.0");
    }

    @Test
    public void aCoordinateWithThreePartsIsRefused() {
        assertModuleRefused("dev.framebind:plugin:https");
    }

    @Test
    public void aCoordinateWithFourPartsIsRefused() {
        assertModuleRefused("dev.framebind:plugin-https:0.1.0:sources");
    }

    @Test
    public void aCoordinateWithASpaceIsRefused() {
        assertModuleRefused("dev.framebind: plugin-https");
        assertModuleRefused("dev framebind:plugin-https");
    }

    @Test
    public void aCoordinateWithAnEmptyNameIsRefused() {
        assertModuleRefused("dev.framebind:");
        assertModuleRefused("dev.framebind::plugin-https");
    }

    @Test
    public void aCoordinateWithAnotherCharacterIsRefused() {
        assertModuleRefused("dev.framebind:plugin-https@aar");
        assertModuleRefused("d\u00e9v.framebind:plugin-https");
        assertModuleRefused("dev/framebind:plugin-https");
    }

    @Test
    public void aCoordinatePartStartingWithPunctuationIsRefused() {
        assertModuleRefused("..:..");
        assertModuleRefused("-a:b");
        assertModuleRefused("a:.b");
    }

    @Test
    public void anEmptyGroupReadsAsAGradlePath() {
        // ":name" is a Gradle project path, so it never reaches the coordinate rule.
        parse(pluginEntry(":plugin-https"));
    }

    @Test
    public void badPluginClassFails() {
        assertFails(
                VALID + "plugin.example-plugin.module = :example\nplugin.example-plugin.class ="
                        + " 1B\n",
                "plugin.example-plugin.class: not a top-level Java or Kotlin class name (a dollar"
                        + " sign is refused)");
    }

    @Test
    public void aNestedPluginClassFails() {
        assertFails(
                VALID + "plugin.example-plugin.module = :example\nplugin.example-plugin.class ="
                        + " a.Outer$Inner\n",
                "plugin.example-plugin.class: not a top-level Java or Kotlin class name (a dollar"
                        + " sign is refused)");
    }

    @Test
    public void badPluginCrateNameFails() {
        assertFails(
                VALID + "plugin.9bad.module = :example\nplugin.9bad.class = a.B\n",
                "plugin.9bad.class: the name between plugin. and .class is not a Cargo package"
                        + " name",
                "plugin.9bad.module: the name between plugin. and .module is not a Cargo package"
                        + " name");
    }

    @Test
    public void pluginClassWithoutModuleFails() {
        assertFails(
                VALID + "plugin.example-plugin.class = a.B\n",
                "plugin.example-plugin.module: required with plugin.example-plugin.class, and"
                        + " missing");
    }

    @Test
    public void pluginKeyWithoutFieldIsUnknown() {
        assertFails(VALID + "plugin.example-plugin = a.B\n", "plugin.example-plugin: unknown key");
    }

    @Test
    public void pluginKeyWithAnotherFieldIsUnknown() {
        assertFails(VALID + "plugin.example-plugin.name = a.B\n",
                "plugin.example-plugin.name: unknown key");
    }

    @Test
    public void allowScreenshotsNotBooleanFails() {
        assertFails(
                VALID + "app.allow-screenshots = yes\n",
                "app.allow-screenshots: the value must be true or false");
    }

    @Test
    public void envNamesTheBuildSetsItselfFail() {
        // The Cargo task sets these, and AGP and the plugin write these BuildConfig fields; a
        // manifest value would replace them, or change how cargo and rustc build.
        for (String name :
                List.of(
                        "PATH",
                        "HOME",
                        "ANDROID_NDK_HOME",
                        "CARGO_INCREMENTAL",
                        "CARGO_TARGET_DIR",
                        "RUSTFLAGS",
                        "RUSTDOCFLAGS",
                        "RUSTC",
                        "RUSTC_WRAPPER",
                        "RUSTUP_TOOLCHAIN",
                        "ALLOW_SCREENSHOTS",
                        "DEBUG",
                        "APPLICATION_ID",
                        "BUILD_TYPE",
                        "FLAVOR",
                        "VERSION_CODE",
                        "VERSION_NAME")) {
            assertFails(
                    VALID + "app.env." + name + " = x\n",
                    "app.env." + name + ": the build sets this name itself; choose another name");
        }
    }

    @Test
    public void envNamesChangingToolchainOrLoaderFail() {
        // Each changes which compiler, linker, loader or NDK the Cargo build uses.
        for (String name :
                List.of(
                        "LD_PRELOAD",
                        "LD_LIBRARY_PATH",
                        "DYLD_INSERT_LIBRARIES",
                        "DYLD_LIBRARY_PATH",
                        "CC",
                        "CXX",
                        "AR",
                        "LD",
                        "CFLAGS",
                        "CXXFLAGS",
                        "CC_X86_64_LINUX_ANDROID",
                        "CFLAGS_AARCH64_LINUX_ANDROID",
                        "TARGET_CC",
                        "TARGET_CFLAGS",
                        "HOST_CC",
                        "HOST_CXXFLAGS",
                        "BINDGEN_EXTRA_CLANG_ARGS",
                        "TMPDIR",
                        "SHELL",
                        "ANDROID_NDK_ROOT",
                        "ANDROID_NDK",
                        "NDK_HOME",
                        "RUST_TARGET_PATH",
                        "LIBRARY_PATH",
                        "CPATH",
                        "C_INCLUDE_PATH",
                        "CPLUS_INCLUDE_PATH",
                        "PKG_CONFIG",
                        "PKG_CONFIG_PATH",
                        "PKG_CONFIG_SYSROOT_DIR",
                        "BASH_ENV",
                        "OPENSSL_DIR",
                        "OPENSSL_STATIC")) {
            assertFails(
                    VALID + "app.env." + name + " = x\n",
                    "app.env." + name + ": the build sets this name itself; choose another name");
        }
    }

    @Test
    public void namesThatOnlyContainADeniedWordPass() {
        parse(VALID + "app.env.API_HOST = a\napp.env.TARGETS = b\napp.env.CCX = c\n"
                + "app.env.PKG_CONFIGURATION = d\napp.env.OPENSSL = e\n");
    }

    @Test
    public void anEnvNameOfMoreThan64CharactersFails() {
        String name = "N".repeat(ManifestValidator.MAX_ENV_NAME);
        parse(VALID + "app.env." + name + " = x\n");
        assertFails(
                VALID + "app.env." + name + "N = x\n",
                "app.env." + name + "N: the name after app.env. is longer than 64 characters");
    }

    @Test
    public void anEnvValueOfMoreThan4096CharactersFails() {
        String value = "v".repeat(ManifestValidator.MAX_ENV_VALUE);
        parse(VALID + "app.env.HOSTNAME = " + value + "\n");
        assertFails(
                VALID + "app.env.HOSTNAME = " + value + "v\n",
                "app.env.HOSTNAME: the value is longer than 4096 characters");
    }

    @Test
    public void moreThan64EnvEntriesFail() {
        StringBuilder text = new StringBuilder(VALID);
        for (int index = 0; index < ManifestValidator.MAX_ENV_ENTRIES; index++) {
            text.append("app.env.NAME_").append(index).append(" = x\n");
        }
        parse(text.toString());
        text.append("app.env.ONE_MORE = x\n");
        assertFails(text.toString(), "app.env.*: the manifest holds more than 64 app.env keys");
    }

    @Test
    public void envValuesAreReadByName() {
        assertEquals(
                java.util.Map.of("API_HOST", "example.org", "SAMPLE", "a b"),
                parse(VALID + "app.env.API_HOST = example.org\napp.env.SAMPLE = a b\n").getEnv());
    }

    @Test
    public void envWithoutNameFails() {
        assertFails(
                VALID + "app.env. = value\n",
                "app.env.: the name after app.env. must be upper-case letters, digits and"
                        + " underscores,"
                        + " starting with a letter");
    }

    @Test
    public void malformedUnicodeEscapeFails() {
        assertFails(VALID + "app.env.HOST = a\\u00zz\n",
                "app.env.HOST: line 5 holds a malformed \\u escape");
    }

    @Test
    public void shortUnicodeEscapeAtTheEndFails() {
        assertFails(VALID + "app.env.HOST = a\\u00\n",
                "app.env.HOST: line 5 holds a malformed \\u escape");
    }

    @Test
    public void wellFormedEscapesPass() {
        // A backslash-u escape with four hex digits, and an escaped backslash then a plain u.
        parse(VALID + "app.env.HOST = a\\u0041\\\\ub\n");
    }

    @Test
    public void permissionWithoutFullNameFails() {
        assertFails(
                VALID + "permission.CAMERA = true\n",
                "permission.CAMERA: not a permission's full name, such as"
                        + " android.permission.CAMERA");
    }

    @Test
    public void everyFailureIsReportedAtOnce() {
        assertFails(
                VALID.replace("dev.framebind.example", "a").replace(
                        "app.rust.crate = example-app-android\n", ""),
                "app.android.id: not an application id (two or more names joined by dots, each a"
                        + " letter"
                        + " followed by letters, digits or underscores)",
                "app.rust.crate: required, and missing");
    }

    @Test
    public void malformedApplicationIdsFail() {
        for (String id : List.of("a", "a..b", "a.b-c", "a.1b", ".a.b", "a.b.")) {
            assertFails(
                    VALID.replace("dev.framebind.example", id),
                    "app.android.id: not an application id (two or more names joined by dots, each"
                            + " a"
                            + " letter followed by letters, digits or underscores)");
        }
    }

    @Test
    public void backslashInAKeyFails() {
        // Properties reads app.rust\.crate as app.rust.crate, so it would replace the line above.
        assertFails(
                VALID + "app.rust\\.crate = other-app-android\n",
                "app.rust\\\\.crate: line 5 holds a backslash in its key; write the key without"
                        + " escapes");
    }

    @Test
    public void controlCharacterInAKeyIsEscapedInTheMessage() {
        assertFails(VALID + "app.x\u001by = 1\n", "app.x\\u001by: unknown key");
    }

    @Test
    public void verticalTabBeforeAKeyIsPartOfTheKeyAsInProperties() {
        // Properties counts only space, tab and form feed as blanks, so a vertical tab starts
        // the key: this is a key of its own, unknown, and not a second app.rust.crate.
        assertFails(VALID + "\u000Bapp.rust.crate = other\n", "\\u000bapp.rust.crate: unknown key");
    }

    @Test
    public void duplicateKeyWithAColonSeparatorFails() {
        assertFails(VALID + "app.rust.crate: other\n",
                "app.rust.crate: given twice, on lines 4 and 5");
    }

    @Test
    public void duplicateKeyAfterLeadingBlanksFails() {
        assertFails(VALID + "\t\f app.rust.crate = other\n",
                "app.rust.crate: given twice, on lines 4 and 5");
    }

    @Test
    public void keyContinuedAcrossLinesFails() {
        assertFails(
                VALID + "app.env.\\\nHOST = x\n",
                "app.env.\\\\: line 5 holds a backslash in its key; write the key without escapes",
                "app.env.\\\\: line 5 ends in a backslash; a value continued on the next line is"
                        + " not accepted");
    }

    @Test
    public void fullwidthDigitsAreNotHexDigits() {
        // Character.digit counts fullwidth digits as digits; Properties takes ASCII hex only.
        assertFails(
                VALID + "app.env.HOST = \\u\uFF10\uFF10\uFF10\uFF11\n",
                "app.env.HOST: line 5 holds a malformed \\u escape");
    }

    @Test
    public void malformedEscapeThatPassesTheScanStillFailsInTheMessageForm() {
        // The load itself, past the scan: a guard against any other disagreement between the
        // scan and Properties.
        GradleException failure =
                assertThrows(
                        GradleException.class,
                        () -> AppManifest.load(manifest,
                                "app.env.HOST = \\u\uFF10\uFF10\uFF10\uFF11\n"));
        assertEquals(prefix() + "framebindApp.manifest: holds a malformed \\u escape",
                failure.getMessage());
    }

    @Test
    public void byteOrderMarkIsSkipped() {
        byte[] text = VALID.getBytes(StandardCharsets.UTF_8);
        byte[] withMark = new byte[text.length + 3];
        withMark[0] = (byte) 0xEF;
        withMark[1] = (byte) 0xBB;
        withMark[2] = (byte) 0xBF;
        System.arraycopy(text, 0, withMark, 3, text.length);
        assertEquals("dev.framebind.example", AppManifest.parse(manifest,
                withMark).getApplicationId());
    }

    @Test
    public void textThatIsNotUtf8Fails() {
        byte[] latin1 = ("# café\n" + VALID).getBytes(StandardCharsets.ISO_8859_1);
        GradleException failure =
                assertThrows(GradleException.class, () -> AppManifest.parse(manifest, latin1));
        assertEquals(
                prefix() + "framebindApp.manifest: not UTF-8 text; save the file as UTF-8",
                failure.getMessage());
    }

    private static String pluginEntry(String module) {
        return VALID
                + "plugin.framebind-plugin-https.module = "
                + module
                + "\nplugin.framebind-plugin-https.class ="
                + " dev.framebind.plugin.https.HttpsPlugin\n";
    }

    /** The failure names the key and never the value. */
    private void assertModuleRefused(String module) {
        assertFails(pluginEntry(module), "plugin.framebind-plugin-https.module: " + MODULE_WHAT);
    }

    private AppManifest parse(String text) {
        return AppManifest.parse(manifest, text.getBytes(StandardCharsets.UTF_8));
    }

    /** Asserts the exact failure: one line per {@code keyAndWhat}, each after the file's prefix. */
    private void assertFails(String text, String... keyAndWhat) {
        GradleException failure = assertThrows(GradleException.class, () -> parse(text));
        StringBuilder expected = new StringBuilder();
        for (String line : keyAndWhat) {
            expected.append(expected.length() == 0 ? "" : "\n").append(prefix()).append(line);
        }
        assertEquals(expected.toString(), failure.getMessage());
    }

    private String prefix() {
        return "framebind-app: " + manifest.getPath() + ": ";
    }
}
