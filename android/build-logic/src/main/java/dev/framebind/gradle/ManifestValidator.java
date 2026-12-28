package dev.framebind.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeSet;
import java.util.regex.Pattern;

/**
 * Checks every key and value of a manifest and collects all failures. A message names the key,
 * never the value.
 */
final class ManifestValidator {
    private static final Pattern APPLICATION_ID =
            Pattern.compile("[a-zA-Z][a-zA-Z0-9_]*(\\.[a-zA-Z][a-zA-Z0-9_]*)+");
    private static final Pattern GRADLE_PATH = Pattern.compile("(:[A-Za-z0-9_][A-Za-z0-9_.-]*)+");
    // Without a version, which stays in the app's dependency line. Each part starts with a letter
    // or digit, so ".." never passes.
    private static final Pattern MAVEN_MODULE =
            Pattern.compile("[A-Za-z0-9][A-Za-z0-9._-]*:[A-Za-z0-9][A-Za-z0-9._-]*");
    private static final Pattern CARGO_PACKAGE = Pattern.compile("[A-Za-z][A-Za-z0-9_-]*");
    private static final Pattern ENV_NAME = Pattern.compile("[A-Z][A-Z0-9_]*");
    // No dollar sign, which nested classes have. The generated metadata uses the simple name.
    private static final Pattern CLASS_NAME =
            Pattern.compile("[A-Za-z_][A-Za-z0-9_]*(\\.[A-Za-z_][A-Za-z0-9_]*)*");
    private static final Pattern PERMISSION =
            Pattern.compile("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z0-9_]+)+");

    private static final String ENV_PREFIX = AppManifest.ENV_PREFIX;
    private static final Set<String> RESERVED_ENV_NAMES =
            Set.of(
                    "PATH",
                    "HOME",
                    "ANDROID_NDK_HOME",
                    "RUSTFLAGS",
                    "RUSTDOCFLAGS",
                    AndroidSettings.ALLOW_SCREENSHOTS_FIELD,
                    "DEBUG",
                    "APPLICATION_ID",
                    "BUILD_TYPE",
                    "FLAVOR",
                    "VERSION_CODE",
                    "VERSION_NAME",
                    "CC",
                    "CXX",
                    "AR",
                    "LD",
                    "CFLAGS",
                    "CXXFLAGS",
                    "TMPDIR",
                    "SHELL",
                    "ANDROID_NDK_ROOT",
                    "ANDROID_NDK",
                    "NDK_HOME",
                    "RUST_TARGET_PATH");

    /** Variables of the C compilers, bindgen, the dynamic loaders, cargo, rustc and rustup. */
    private static final List<String> RESERVED_ENV_PREFIXES =
            List.of(
                    "CARGO_", "RUSTC", "RUSTUP_", "CC_", "CXX_", "AR_", "CFLAGS_", "CXXFLAGS_",
                    "TARGET_", "HOST_", "BINDGEN_", "LD_", "DYLD_");

    static final int MAX_ENV_NAME = 64;

    /** In characters. */
    static final int MAX_ENV_VALUE = 4096;

    static final int MAX_ENV_ENTRIES = 64;

    /** In characters. */
    static final int MAX_SECURITY_REASON = 512;

    private static final String PLUGIN_PREFIX = AppManifest.PLUGIN_PREFIX;
    private static final String PERMISSION_PREFIX = AppManifest.PERMISSION_PREFIX;

    private final File file;
    private final SortedMap<String, String> values;
    private final List<String> problems = new ArrayList<>();
    private final TreeSet<String> pluginModules = new TreeSet<>();
    private final TreeSet<String> pluginClasses = new TreeSet<>();

    private ManifestValidator(File file, SortedMap<String, String> values) {
        this.file = file;
        this.values = values;
    }

    /**
     * One message for each failure.
     *
     * @param file the manifest, named in each message
     * @param values the keys and their values, without surrounding white space
     */
    static List<String> validate(File file, SortedMap<String, String> values) {
        ManifestValidator validator = new ManifestValidator(file, values);
        validator.checkEachKey();
        validator.checkEnvCount();
        validator.checkRequiredKeys();
        validator.checkPluginPairs();
        return validator.problems;
    }

    private void checkEachKey() {
        values.forEach(
                (key, value) -> {
                    if (value.isEmpty()) {
                        fail(key, "the value is empty");
                    } else {
                        checkKey(key, value);
                    }
                });
    }

    private void checkKey(String key, String value) {
        switch (key) {
            case AppManifest.APPLICATION_ID -> expect(
                    key,
                    APPLICATION_ID.matcher(value).matches(),
                    "not an application id (two or more names joined by dots, each a letter"
                            + " followed by letters, digits or underscores)");
            case AppManifest.GRADLE_ROOT -> checkFolder(
                    key, value, AppManifest.GRADLE_SETTINGS_FILES);
            case AppManifest.APP_MODULE -> expect(
                    key,
                    GRADLE_PATH.matcher(value).matches(),
                    "not a Gradle project path such as :app");
            case AppManifest.RUST_WORKSPACE -> checkFolder(
                    key, value, List.of(AppManifest.CARGO_MANIFEST));
            case AppManifest.RUST_CRATE -> expect(
                    key, CARGO_PACKAGE.matcher(value).matches(), "not a Cargo package name");
            case AppManifest.ALLOW_SCREENSHOTS -> expect(
                    key,
                    value.equals("true") || value.equals("false"),
                    "the value must be true or false");
            default -> checkPrefixedKey(key, value);
        }
    }

    private void checkPrefixedKey(String key, String value) {
        if (key.startsWith(ENV_PREFIX)) {
            checkEnv(key, value);
        } else if (key.startsWith(PLUGIN_PREFIX)) {
            checkPlugin(key, value);
        } else if (key.startsWith(PERMISSION_PREFIX)) {
            expect(
                    key,
                    PERMISSION.matcher(key.substring(PERMISSION_PREFIX.length())).matches(),
                    "not a permission's full name, such as android.permission.CAMERA");
            expect(key, value.equals("true"), "the value must be true");
        } else if (SecurityOptOut.isKnownKey(key)
                || key.equals(NetworkConfigRules.USER_CA_IN_DEBUG)) {
            checkSecurityReason(key, value);
        } else {
            fail(key, "unknown key");
        }
    }

    private void checkEnv(String key, String value) {
        String name = key.substring(ENV_PREFIX.length());
        if (!ENV_NAME.matcher(name).matches()) {
            fail(
                    key,
                    "the name after app.env. must be upper-case letters, digits and underscores,"
                            + " starting with a letter");
        } else if (name.length() > MAX_ENV_NAME) {
            fail(key, "the name after app.env. is longer than " + MAX_ENV_NAME + " characters");
        } else if (isSetByTheBuild(name)) {
            fail(key, "the build sets this name itself; choose another name");
        }
        expect(
                key,
                value.chars().noneMatch(Character::isISOControl),
                "the value holds a control character");
        expect(
                key,
                value.length() <= MAX_ENV_VALUE,
                "the value is longer than " + MAX_ENV_VALUE + " characters");
    }

    private void checkSecurityReason(String key, String value) {
        expect(
                key,
                value.chars().noneMatch(Character::isISOControl),
                "the value holds a control character");
        expect(
                key,
                value.length() <= MAX_SECURITY_REASON,
                "the value is longer than " + MAX_SECURITY_REASON + " characters");
    }

    private void checkEnvCount() {
        long count = values.keySet().stream().filter(key -> key.startsWith(ENV_PREFIX)).count();
        expect(
                ENV_PREFIX + "*",
                count <= MAX_ENV_ENTRIES,
                "the manifest holds more than " + MAX_ENV_ENTRIES + " app.env keys");
    }

    /** Whether the build sets the variable itself, or it changes how the tools work. */
    private static boolean isSetByTheBuild(String name) {
        return RESERVED_ENV_NAMES.contains(name)
                || RESERVED_ENV_PREFIXES.stream().anyMatch(name::startsWith)
                || Executables.isBuildScriptVariable(name);
    }

    private void checkPlugin(String key, String value) {
        String rest = key.substring(PLUGIN_PREFIX.length());
        int dot = rest.lastIndexOf('.');
        String crate = dot > 0 ? rest.substring(0, dot) : "";
        String field = dot > 0 ? rest.substring(dot + 1) : "";
        if (field.equals("module")) {
            pluginModules.add(crate);
            expect(
                    key,
                    GRADLE_PATH.matcher(value).matches() || MAVEN_MODULE.matcher(value).matches(),
                    "not a Gradle project path such as :plugin-demo or a Maven group:name such as"
                            + " dev.framebind:plugin-https (each part a letter or digit, then"
                            + " letters, digits, dots, dashes or underscores; no version)");
        } else if (field.equals("class")) {
            pluginClasses.add(crate);
            expect(
                    key,
                    CLASS_NAME.matcher(value).matches(),
                    "not a top-level Java or Kotlin class name (a dollar sign is refused)");
        } else {
            fail(key, "unknown key");
            return;
        }
        expect(
                key,
                CARGO_PACKAGE.matcher(crate).matches(),
                "the name between plugin. and ." + field + " is not a Cargo package name");
    }

    /** A relative path to a folder that holds one of {@code markers}. */
    private void checkFolder(String key, String value, List<String> markers) {
        if (new File(value).isAbsolute()) {
            fail(key, "the path must be relative to the manifest's folder");
            return;
        }
        File folder = new File(file.getParentFile(), value);
        if (!folder.isDirectory()) {
            fail(key, "no such folder");
        } else if (markers.stream().noneMatch(marker -> new File(folder, marker).isFile())) {
            fail(key, "the folder holds no " + String.join(" or ", markers));
        }
    }

    private void checkRequiredKeys() {
        for (String key :
                List.of(
                        AppManifest.APPLICATION_ID,
                        AppManifest.GRADLE_ROOT,
                        AppManifest.RUST_WORKSPACE,
                        AppManifest.RUST_CRATE)) {
            if (!values.containsKey(key)) {
                fail(key, "required, and missing");
            }
        }
    }

    /** A plugin needs both its module and its class. */
    private void checkPluginPairs() {
        for (String crate : pluginModules) {
            if (!pluginClasses.contains(crate)) {
                fail(
                        pluginKey(crate, "class"),
                        "required with " + pluginKey(crate, "module") + ", and missing");
            }
        }
        for (String crate : pluginClasses) {
            if (!pluginModules.contains(crate)) {
                fail(
                        pluginKey(crate, "module"),
                        "required with " + pluginKey(crate, "class") + ", and missing");
            }
        }
    }

    private static String pluginKey(String crate, String field) {
        return PLUGIN_PREFIX + crate + "." + field;
    }

    private void expect(String key, boolean holds, String what) {
        if (!holds) {
            fail(key, what);
        }
    }

    private void fail(String key, String what) {
        problems.add(FailureMessage.of(file, key, what));
    }
}
