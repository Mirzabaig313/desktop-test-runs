package dev.framebind.gradle;

import java.io.File;
import java.math.BigInteger;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.gradle.api.GradleException;

/**
 * A plugin crate: a package whose {@code [package.metadata.framebind]} says
 * {@code kind = "plugin"}, with the values its native half must match (D-PLUGIN-06).
 *
 * @param name the package name
 * @param channel the plugin's channel
 * @param sensitive whether the channel's messages are sensitive
 * @param maxMessage the largest message, in bytes, within Kotlin's {@code Int}
 */
record PluginCrate(String name, String channel, boolean sensitive, int maxMessage) {
    private static final String TABLE = "package.metadata.framebind";
    private static final Set<String> KEYS = Set.of("kind", "channel", "sensitive", "max-message");
    /** The kinds defined; a table of another kind is refused rather than skipped. */
    private static final List<String> KINDS = List.of("plugin");
    private static final int MAX_CHANNEL = 128;
    private static final Pattern CHANNEL = Pattern.compile("[a-z0-9_-]+(\\.[a-z0-9_-]+)+");
    /**
     * The channel prefix AGENTS.md rule 10 reserves for the framework's own channels; only a crate
     * named {@link #FRAMEWORK_CRATE_PREFIX}{@code *} may use it. This build-time
     * check, on the channel in the crate's {@code Cargo.toml} metadata, is the only one: the
     * Kotlin host's {@code PluginBridge.start} does not check the prefix. The check reads the
     * crate's name only: it keeps an app's or a third party's plugin off the
     * framework's channels by mistake, and is no proof of where a crate comes from.
     */
    private static final String FRAMEWORK_CHANNEL_PREFIX = "framebind.";

    private static final String FRAMEWORK_CRATE_PREFIX = "framebind-";
    private static final Pattern PACKAGE_NAME = Pattern.compile("[A-Za-z0-9_-]+");
    /** The longest key a message shows; a longer one is cut and ends in {@code ...}. */
    static final int MAX_KEY_SHOWN = 64;
    private static final Pattern LIST_LINE =
            Pattern.compile(
                    "([A-Za-z0-9_-]+) channel=([A-Za-z0-9._-]+) sensitive=(true|false)"
                            + " max-message=([0-9]{1,10})");
    private static final BigInteger LARGEST = BigInteger.valueOf(Integer.MAX_VALUE);

    /**
     * Checks a package's {@code [package.metadata.framebind]} table.
     *
     * @param name the package name
     * @param cargoToml the package's {@code Cargo.toml}, named in each failure
     * @param table the table as {@code cargo metadata} printed it
     * @param problems where each failure message is added
     * @return the plugin crate, or null when the package is not a plugin or its table is at fault
     */
    static PluginCrate read(String name, File cargoToml, Object table, List<String> problems) {
        if (!(table instanceof Map<?, ?> fields)) {
            problems.add(FailureMessage.of(cargoToml, TABLE, "must be a table"));
            return null;
        }
        if (!(fields.get("kind") instanceof String kind)) {
            problems.add(failure(cargoToml, "kind", "must be a string"));
            return null;
        }
        if (!KINDS.contains(kind)) {
            problems.add(failure(cargoToml, "kind", "must be one of: " + String.join(", ", KINDS)));
            return null;
        }
        int before = problems.size();
        if (!PACKAGE_NAME.matcher(name).matches()) {
            problems.add(
                    FailureMessage.of(
                            cargoToml, "package.name", "must be letters, digits, '_' or '-'"));
        }
        for (String key : new TreeSet<>(fields.keySet().stream().map(String::valueOf).toList())) {
            if (!KEYS.contains(key)) {
                problems.add(failure(cargoToml, shown(key), "unknown key"));
            }
        }
        checkChannel(name, cargoToml, fields.get("channel"), problems);
        Integer maxMessage = wholeNumberInRange(fields.get("max-message"));
        if (maxMessage == null) {
            problems.add(
                    failure(
                            cargoToml,
                            "max-message",
                            "must be a whole number from 1 to 2147483647"));
        }
        if (!(fields.get("sensitive") instanceof Boolean)) {
            problems.add(failure(cargoToml, "sensitive", "must be true or false"));
        }
        if (problems.size() > before) {
            return null;
        }
        return new PluginCrate(
                name,
                (String) fields.get("channel"),
                (Boolean) fields.get("sensitive"),
                maxMessage);
    }

    /**
     * The channel's form, and the {@code framebind.} prefix kept for the framework's own crates.
     */
    private static void checkChannel(
            String name, File cargoToml, Object value, List<String> problems) {
        if (!(value instanceof String channel) || !isChannel(channel)) {
            problems.add(
                    failure(
                            cargoToml,
                            "channel",
                            "must be two or more parts joined by dots, each of lower-case"
                                    + " letters, digits, '_' or '-', at most 128 characters"));
        } else if (channel.startsWith(FRAMEWORK_CHANNEL_PREFIX)
                && !name.startsWith(FRAMEWORK_CRATE_PREFIX)) {
            problems.add(
                    failure(
                            cargoToml,
                            "channel",
                            "the prefix framebind. is reserved for the framework's own crates,"
                                    + " whose names start with framebind-; choose a channel with"
                                    + " your own prefix"));
        }
    }

    /**
     * The failure for a second plugin crate on a channel another one holds.
     *
     * @param cargoToml the second crate's {@code Cargo.toml}
     * @param holder the crate that holds the channel
     * @return the message
     */
    static String sameChannel(File cargoToml, String holder) {
        return failure(
                cargoToml,
                "channel",
                "the same channel as the plugin crate " + holder + "; each plugin needs its own");
    }

    /**
     * Whether {@code channel} has the reverse-DNS form {@code Channel::plain}'s doc names
     * ({@code crates/framebind-core/src/plugin/channel.rs}). The Rust side enforces no form; this
     * one keeps every channel in {@code plugins.txt}'s character set.
     */
    private static boolean isChannel(String channel) {
        return channel.length() <= MAX_CHANNEL && CHANNEL.matcher(channel).matches();
    }

    /**
     * The crate's line in {@code build/framebind/plugins.txt}, the list of the app's plugins.
     * Every field is validated to {@code [A-Za-z0-9._-]} ({@link #read}), so a line needs no
     * escaping and no value can start a line or a field.
     *
     * @return the line, without its end
     */
    String listLine() {
        return name
                + " channel="
                + channel
                + " sensitive="
                + sensitive
                + " max-message="
                + maxMessage;
    }

    /**
     * Reads a line {@link #listLine} wrote. The list is the plugin's own output, so a line that
     * does not match its form means a stale or altered file, not a manifest at fault.
     *
     * @param list the list's file, named in the failure
     * @param line one line of the list, without its end
     * @return the crate
     * @throws GradleException when the line is not in the form {@link #listLine} writes
     */
    static PluginCrate fromListLine(File list, String line) {
        Matcher match = LIST_LINE.matcher(line);
        if (match.matches()) {
            long maxMessage = Long.parseLong(match.group(4));
            if (maxMessage >= 1 && maxMessage <= Integer.MAX_VALUE) {
                return new PluginCrate(
                        match.group(1),
                        match.group(2),
                        Boolean.parseBoolean(match.group(3)),
                        (int) maxMessage);
            }
        }
        throw new GradleException(
                FailureMessage.of(
                        list,
                        "pluginList",
                        "a line is not a plugin crate's name, channel, sensitive flag and message"
                                + " limit; run checkPluginList again"));
    }

    /**
     * The value when it is a whole number from 1 to {@code Integer.MAX_VALUE}, whatever type the
     * JSON parser chose for it ({@code Integer}, {@code Long}, {@code BigInteger}); null for any
     * other value, a fraction ({@code BigDecimal}) included.
     */
    private static Integer wholeNumberInRange(Object value) {
        if (!(value instanceof Integer || value instanceof Long || value instanceof BigInteger)) {
            return null;
        }
        BigInteger number = new BigInteger(value.toString());
        if (number.signum() <= 0 || number.compareTo(LARGEST) > 0) {
            return null;
        }
        return number.intValue();
    }

    /**
     * The failure for a key of the table. The key goes through {@link FailureMessage} as a key, so
     * its control characters are escaped; {@code what} is the plugin's own text.
     */
    private static String failure(File cargoToml, String key, String what) {
        return FailureMessage.of(cargoToml, TABLE + "." + key, what);
    }

    /** A key from the crate's author, cut to {@link #MAX_KEY_SHOWN} characters. */
    private static String shown(String key) {
        return key.length() > MAX_KEY_SHOWN ? key.substring(0, MAX_KEY_SHOWN) + "..." : key;
    }
}
