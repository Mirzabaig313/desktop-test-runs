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
 * An app's manifest, {@code framebind-app.properties}: a Java properties file, in UTF-8, that
 * declares the app to the plugin. Reading it checks every key; any failure fails the build.
 */
public final class AppManifest {
    /** The manifest's file name, in the app module's folder unless the extension names another. */
    public static final String FILE_NAME = "framebind-app.properties";

    /** The application id (required). */
    static final String APPLICATION_ID = "app.android.id";
    /** The Gradle root that builds the app, relative to the manifest's folder (required). */
    static final String GRADLE_ROOT = "app.android.project";
    /** The app module's Gradle path (optional, {@code :app} when absent). */
    static final String APP_MODULE = "app.android.module";
    /** The Cargo workspace's folder, relative to the manifest's folder (required). */
    static final String RUST_WORKSPACE = "app.rust.workspace";
    /** The app's Cargo package (required). */
    static final String RUST_CRATE = "app.rust.crate";
    /** Whether a release build may allow screenshots (optional, true when absent). */
    static final String ALLOW_SCREENSHOTS = "app.allow-screenshots";
    /** The prefix of the keys that list the permissions the app may request. */
    static final String PERMISSION_PREFIX = "permission.";
    /** The prefix of the keys that hand a build value to Cargo and {@code BuildConfig}. */
    static final String ENV_PREFIX = "app.env.";
    /** The prefix of the keys that name a plugin's Gradle module and class. */
    static final String PLUGIN_PREFIX = "plugin.";

    /** The files one of which marks a folder as a Gradle root. */
    static final List<String> GRADLE_SETTINGS_FILES =
            List.of("settings.gradle.kts", "settings.gradle");
    /** The file that marks a folder as a Cargo workspace. */
    static final String CARGO_MANIFEST = "Cargo.toml";

    /** The extension setting that names the manifest: the key of a failure of the file itself. */
    private static final String MANIFEST_SETTING = "framebindApp.manifest";

    private final File file;
    private final SortedMap<String, String> values;

    private AppManifest(File file, SortedMap<String, String> values) {
        this.file = file;
        this.values = values;
    }

    /**
     * Reads and checks the manifest at {@code file}.
     *
     * @param file the manifest
     * @return the checked manifest
     * @throws GradleException naming the file and every key at fault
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
     * Checks a manifest's bytes. The plugin reads them through Gradle's providers, so the
     * configuration cache sees the file as an input; a task reads them with {@link #read}. Both
     * go through this one decoder.
     *
     * @param file the manifest, named in failures; relative paths resolve against its folder
     * @param bytes the manifest's content, UTF-8, with or without a byte-order mark
     * @return the checked manifest
     * @throws GradleException naming the file and every key at fault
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
     * The failure for a manifest file that does not exist.
     *
     * @param file the path the manifest was looked for at
     * @return the failure, to throw
     */
    public static GradleException missingFile(File file) {
        return new GradleException(FailureMessage.of(file, MANIFEST_SETTING, "no such file"));
    }

    /**
     * The application id, {@code app.android.id}.
     *
     * @return the id
     */
    public String getApplicationId() {
        return values.get(APPLICATION_ID);
    }

    /**
     * The Cargo workspace's folder, {@code app.rust.workspace}, resolved against the manifest's
     * folder.
     *
     * @return the folder
     */
    public File getRustWorkspace() {
        return new File(file.getParentFile(), values.get(RUST_WORKSPACE));
    }

    /**
     * The app's Cargo package, {@code app.rust.crate}.
     *
     * @return the package name
     */
    public String getRustCrate() {
        return values.get(RUST_CRATE);
    }

    /**
     * The crates of the {@code plugin.<crate>.*} entries.
     *
     * @return the crate names, sorted
     */
    public SortedSet<String> getPluginCrates() {
        SortedSet<String> crates = new TreeSet<>();
        for (String key : values.keySet()) {
            if (key.startsWith(PLUGIN_PREFIX)) {
                crates.add(key.substring(PLUGIN_PREFIX.length(), key.lastIndexOf('.')));
            }
        }
        return crates;
    }

    /**
     * The Kotlin class of each plugin entry, {@code plugin.<crate>.class}.
     *
     * @return the class names by crate, sorted by crate
     */
    public SortedMap<String, String> getPluginClasses() {
        SortedMap<String, String> classes = new TreeMap<>();
        for (String crate : getPluginCrates()) {
            classes.put(crate, values.get(PLUGIN_PREFIX + crate + ".class"));
        }
        return classes;
    }

    /**
     * The build values, {@code app.env.<NAME>}: each reaches Cargo as the environment variable
     * {@code <NAME>} and Kotlin as the {@code BuildConfig} field {@code <NAME>}.
     *
     * @return the values by name, sorted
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

    /**
     * The permissions the app may request: the names of the {@code permission.*} keys.
     *
     * @return the full permission names, sorted
     */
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
     * The {@code security.off.*} keys: the protections the app acknowledges it turned off
     * ({@link SecurityOptOut}).
     *
     * @return the keys, sorted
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

    /**
     * Whether a release build may allow screenshots, {@code app.allow-screenshots}; true when
     * the key is absent.
     *
     * @return the setting
     */
    public boolean allowsScreenshots() {
        return !"false".equals(values.get(ALLOW_SCREENSHOTS));
    }

    /**
     * The files whose presence the checks read: the Gradle root's settings files and the
     * workspace's {@code Cargo.toml}. A task that runs the checks declares them as inputs.
     *
     * @return the files, present or not
     */
    public List<File> getFilesChecked() {
        File folder = file.getParentFile();
        File gradleRoot = new File(folder, values.get(GRADLE_ROOT));
        return List.of(
                new File(gradleRoot, GRADLE_SETTINGS_FILES.get(0)),
                new File(gradleRoot, GRADLE_SETTINGS_FILES.get(1)),
                new File(new File(folder, values.get(RUST_WORKSPACE)), CARGO_MANIFEST));
    }

    /**
     * Decodes strict UTF-8. A leading byte-order mark is skipped: some editors write one, and
     * left in it would become part of the first key.
     */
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
     * Loads the keys and values. The line scan refuses what Properties throws on (a malformed
     * {@code \\u} escape) and names the key and the line; the catch here guards against any other
     * disagreement between the two, so even then the failure keeps the plugin's form.
     *
     * @param file the manifest, named in a failure
     * @param text the manifest's text
     * @return the keys and their values, stripped of white space
     */
    static SortedMap<String, String> load(File file, String text) {
        Properties properties = new Properties();
        try {
            properties.load(new StringReader(text));
        } catch (IllegalArgumentException e) {
            throw new GradleException(
                    FailureMessage.of(file, MANIFEST_SETTING, "holds a malformed \\u escape"), e);
        } catch (IOException e) {
            // Properties.load declares it; a StringReader never throws it.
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
     * The failure for a manifest file that exists but cannot be read.
     *
     * @param file the manifest
     * @param cause the error, kept as the failure's cause; null when there is none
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
