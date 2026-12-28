package dev.framebind.gradle;

import java.io.File;
import java.io.IOException;
import java.io.StringReader;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;
import java.util.Properties;
import java.util.SortedMap;
import java.util.SortedSet;
import java.util.TreeMap;
import java.util.TreeSet;
import org.gradle.api.GradleException;

/**
 * An app's manifest, {@code framebind-app.properties}: a Java properties file in UTF-8. Reading it
 * checks every key.
 */
public final class AppManifest {
    /** The default file name, in the app module's folder. */
    public static final String FILE_NAME = "framebind-app.properties";

    /** The application id. Required. */
    static final String APPLICATION_ID = "app.android.id";
    /** The Gradle root that builds the app, relative to the manifest's folder. Required. */
    static final String GRADLE_ROOT = "app.android.project";
    /** The app module's Gradle path. {@code :app} when absent. */
    static final String APP_MODULE = "app.android.module";
    /** The Cargo workspace's folder, relative to the manifest's folder. Required. */
    static final String RUST_WORKSPACE = "app.rust.workspace";
    /** The app's Cargo package. Required. */
    static final String RUST_CRATE = "app.rust.crate";
    /** Whether a release build may allow screenshots. True when absent. */
    static final String ALLOW_SCREENSHOTS = "app.allow-screenshots";
    /** Starts the keys that list the permissions that the app may request. */
    static final String PERMISSION_PREFIX = "permission.";
    /** Starts the keys whose value goes to Cargo and to {@code BuildConfig}. */
    static final String ENV_PREFIX = "app.env.";
    /** Starts the keys that name a plugin's Gradle module and class. */
    static final String PLUGIN_PREFIX = "plugin.";

    /** One of these files marks a folder as a Gradle root. */
    static final List<String> GRADLE_SETTINGS_FILES =
            List.of("settings.gradle.kts", "settings.gradle");
    /** This file marks a folder as a Cargo workspace. */
    static final String CARGO_MANIFEST = "Cargo.toml";

    /** The key of a failure about the whole file. */
    private static final String MANIFEST_SETTING = "framebindApp.manifest";

    private final File file;
    private final SortedMap<String, String> values;

    private AppManifest(File file, SortedMap<String, String> values) {
        this.file = file;
        this.values = values;
    }

    /**
     * Reads and checks a manifest.
     *
     * @param file the manifest
     * @return the checked manifest
     * @throws GradleException naming every key at fault
     */
    public static AppManifest read(File file) {
        if (!file.isFile()) {
            throw missingFile(file);
        }
        byte[] bytes;
        try {
            bytes = Files.readAllBytes(file.toPath());
        } catch (IOException e) {
            throw unreadableFile(file, e);
        }
        return parse(file, bytes);
    }

    /**
     * Checks the content of a manifest.
     *
     * @param file the manifest, named in failures. Its folder is the base of relative paths
     * @param bytes the content in UTF-8, with or without a byte-order mark
     * @return the checked manifest
     * @throws GradleException naming every key at fault
     */
    public static AppManifest parse(File file, byte[] bytes) {
        String text = decode(file, bytes);
        List<String> lineProblems = ManifestLineScan.scan(file, text);
        if (!lineProblems.isEmpty()) {
            throw failure(lineProblems);
        }
        SortedMap<String, String> values = load(file, text);
        List<String> problems = ManifestValidator.validate(file, values);
        if (!problems.isEmpty()) {
            throw failure(problems);
        }
        return new AppManifest(file, values);
    }

    /**
     * The failure for a manifest that does not exist.
     *
     * @param file where the manifest was looked for
     * @return the failure, to throw
     */
    public static GradleException missingFile(File file) {
        return new GradleException(FailureMessage.of(file, MANIFEST_SETTING, "no such file"));
    }

    /** {@return the application id} */
    public String getApplicationId() {
        return values.get(APPLICATION_ID);
    }

    /** {@return the Cargo workspace's folder} */
    public File getRustWorkspace() {
        return new File(file.getParentFile(), values.get(RUST_WORKSPACE));
    }

    /** {@return the app's Cargo package} */
    public String getRustCrate() {
        return values.get(RUST_CRATE);
    }

    /** {@return the crates that have {@code plugin.*} entries, sorted} */
    public SortedSet<String> getPluginCrates() {
        SortedSet<String> crates = new TreeSet<>();
        for (String key : values.keySet()) {
            if (key.startsWith(PLUGIN_PREFIX)) {
                crates.add(key.substring(PLUGIN_PREFIX.length(), key.lastIndexOf('.')));
            }
        }
        return crates;
    }

    /** {@return the Kotlin class of each plugin, by crate} */
    public SortedMap<String, String> getPluginClasses() {
        SortedMap<String, String> classes = new TreeMap<>();
        for (String crate : getPluginCrates()) {
            classes.put(crate, values.get(PLUGIN_PREFIX + crate + ".class"));
        }
        return classes;
    }

    /**
     * {@return the {@code app.env.*} values by name} Cargo gets each as an environment variable and
     * Kotlin as a field of {@code BuildConfig}.
     */
    public SortedMap<String, String> getEnv() {
        SortedMap<String, String> env = new TreeMap<>();
        values.forEach(
                (key, value) -> {
                    if (key.startsWith(ENV_PREFIX)) {
                        env.put(key.substring(ENV_PREFIX.length()), value);
                    }
                });
        return env;
    }

    /** {@return the permissions that the app may request} */
    public SortedSet<String> getPermissions() {
        SortedSet<String> permissions = new TreeSet<>();
        for (String key : values.keySet()) {
            if (key.startsWith(PERMISSION_PREFIX)) {
                permissions.add(key.substring(PERMISSION_PREFIX.length()));
            }
        }
        return permissions;
    }

    /**
     * {@return the {@code security.off.*} keys} Each acknowledges a protection that the app turned
     * off ({@link SecurityOptOut}).
     */
    public SortedSet<String> getSecurityOffKeys() {
        SortedSet<String> keys = new TreeSet<>();
        for (String key : values.keySet()) {
            if (key.startsWith(SecurityOptOut.KEY_PREFIX)) {
                keys.add(key);
            }
        }
        return keys;
    }

    /** {@return whether a release build may allow screenshots} */
    public boolean allowsScreenshots() {
        return !"false".equals(values.get(ALLOW_SCREENSHOTS));
    }

    /**
     * {@return the files whose presence is checked, present or not} A task that reads the manifest
     * declares them as inputs.
     */
    public List<File> getFilesChecked() {
        File folder = file.getParentFile();
        File gradleRoot = new File(folder, values.get(GRADLE_ROOT));
        return List.of(
                new File(gradleRoot, GRADLE_SETTINGS_FILES.get(0)),
                new File(gradleRoot, GRADLE_SETTINGS_FILES.get(1)),
                new File(new File(folder, values.get(RUST_WORKSPACE)), CARGO_MANIFEST));
    }

    /** Some editors write a byte-order mark. Left in, it would become part of the first key. */
    private static String decode(File file, byte[] bytes) {
        boolean mark =
                bytes.length >= 3
                        && bytes[0] == (byte) 0xEF
                        && bytes[1] == (byte) 0xBB
                        && bytes[2] == (byte) 0xBF;
        int start = mark ? 3 : 0;
        try {
            return StandardCharsets.UTF_8
                    .newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                    .decode(ByteBuffer.wrap(bytes, start, bytes.length - start))
                    .toString();
        } catch (CharacterCodingException e) {
            throw new GradleException(
                    FailureMessage.of(
                            file, MANIFEST_SETTING, "not UTF-8 text; save the file as UTF-8"),
                    e);
        }
    }

    /**
     * Loads the keys and values. {@link ManifestLineScan} has already refused what {@code
     * Properties} cannot read, with the line. The catch keeps the form of the failure if the two
     * ever disagree.
     */
    static SortedMap<String, String> load(File file, String text) {
        Properties properties = new Properties();
        try {
            properties.load(new StringReader(text));
        } catch (IllegalArgumentException e) {
            throw new GradleException(
                    FailureMessage.of(file, MANIFEST_SETTING, "holds a malformed \\u escape"), e);
        } catch (IOException e) {
            // A StringReader never throws it.
            throw new GradleException(
                    FailureMessage.of(file, MANIFEST_SETTING, "cannot be read"), e);
        }
        SortedMap<String, String> values = new TreeMap<>();
        for (String key : properties.stringPropertyNames()) {
            values.put(key, properties.getProperty(key).strip());
        }
        return values;
    }

    /**
     * The failure for a manifest that cannot be read.
     *
     * @param file the manifest
     * @param cause the error, or null
     * @return the failure, to throw
     */
    public static GradleException unreadableFile(File file, Throwable cause) {
        return new GradleException(
                FailureMessage.of(file, MANIFEST_SETTING, "cannot be read"), cause);
    }

    private static GradleException failure(List<String> problems) {
        return new GradleException(String.join("\n", problems));
    }
}
