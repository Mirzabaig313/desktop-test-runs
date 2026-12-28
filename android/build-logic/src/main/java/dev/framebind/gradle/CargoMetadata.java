package dev.framebind.gradle;

import groovy.json.JsonException;
import groovy.json.JsonSlurper;
import java.io.File;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.SortedMap;
import java.util.SortedSet;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.regex.Pattern;
import org.gradle.api.GradleException;

/**
 * The output of {@code cargo metadata --format-version 1}. {@code JsonSlurper} comes with Gradle,
 * so no JSON library is needed.
 */
final class CargoMetadata {
    private static final String SHAPE =
            "cargo metadata printed JSON without the fields of format version 1 (packages,"
                    + " workspace_members, resolve.nodes)";

    /** Safe in the file name {@code lib<name>.so}. */
    private static final Pattern LIBRARY_NAME = Pattern.compile("[A-Za-z0-9_]+");

    private final Map<String, Map<?, ?>> packagesById;
    private final List<String> members;
    private final Map<String, List<?>> depsById;

    private CargoMetadata(
            Map<String, Map<?, ?>> packagesById,
            List<String> members,
            Map<String, List<?>> depsById) {
        this.packagesById = packagesById;
        this.members = members;
        this.depsById = depsById;
    }

    /**
     * What the app's crate reaches through normal dependencies.
     *
     * @param packageNames the names of all packages, without the app's crate
     * @param plugins the plugin crates among them, by name
     */
    record Tree(SortedSet<String> packageNames, SortedMap<String, PluginCrate> plugins) {}

    /**
     * Parses the output. A failure names {@code manifest}, the app's manifest.
     *
     * @throws GradleException when it is not JSON of the expected form
     */
    static CargoMetadata parse(File manifest, String json) {
        Object root;
        try {
            root = new JsonSlurper().parseText(json);
        } catch (JsonException | IllegalArgumentException e) {
            throw new GradleException(
                    FailureMessage.of(
                            manifest,
                            AppManifest.RUST_WORKSPACE,
                            "cargo metadata printed output that does not parse as JSON"),
                    e);
        } catch (StackOverflowError e) {
            // The parser recurses for each level, and only the size of the output is limited.
            throw new GradleException(
                    FailureMessage.of(
                            manifest,
                            AppManifest.RUST_WORKSPACE,
                            "cargo metadata printed JSON nested too deeply to parse"),
                    e);
        }
        Map<String, Map<?, ?>> packages = new HashMap<>();
        List<String> members = new ArrayList<>();
        Map<String, List<?>> deps = new HashMap<>();
        boolean shaped =
                root instanceof Map<?, ?> top
                        && readPackages(manifest, top.get("packages"), packages)
                        && readStrings(top.get("workspace_members"), members)
                        && top.get("resolve") instanceof Map<?, ?> resolve
                        && readNodes(resolve.get("nodes"), deps);
        if (!shaped) {
            throw unexpectedShape(manifest);
        }
        return new CargoMetadata(packages, members, deps);
    }

    /**
     * Follows the normal dependencies of {@code appCrate} on every platform. Dev and build
     * dependencies are not part of the library.
     *
     * @param manifest the app's manifest, named in a failure
     * @param appCrate {@code app.rust.crate}
     * @throws GradleException when the workspace has no such crate, or a plugin's metadata is at
     *     fault
     */
    Tree walk(File manifest, String appCrate) {
        String start = member(manifest, appCrate);
        SortedSet<String> names = new TreeSet<>();
        SortedMap<String, PluginCrate> plugins = new TreeMap<>();
        Map<String, File> pluginFiles = new HashMap<>();
        Map<String, String> channelHolders = new HashMap<>();
        List<String> problems = new ArrayList<>();
        // Sorted, so that the messages always come in the same order.
        for (String id : reachedFrom(manifest, start)) {
            Map<?, ?> pkg = packagesById.get(id);
            names.add(name(id));
            if (!(pkg.get("metadata") instanceof Map<?, ?> metadata)
                    || !metadata.containsKey("framebind")) {
                continue;
            }
            File cargoToml = new File((String) pkg.get("manifest_path"));
            PluginCrate plugin =
                    PluginCrate.read(name(id), cargoToml, metadata.get("framebind"), problems);
            if (plugin == null) {
                continue;
            }
            File other = pluginFiles.putIfAbsent(plugin.name(), cargoToml);
            String holder = channelHolders.putIfAbsent(plugin.channel(), plugin.name());
            if (other != null) {
                problems.add(
                        FailureMessage.of(
                                cargoToml,
                                "package.metadata.framebind",
                                plugin.name() + " is in the graph twice, also at "
                                        + FailureMessage.printable(other.getPath())
                                        + "; keep one version"));
            } else if (holder != null) {
                problems.add(PluginCrate.sameChannel(cargoToml, holder));
            } else {
                plugins.put(plugin.name(), plugin);
            }
        }
        if (!problems.isEmpty()) {
            problems.sort(null);
            throw new GradleException(String.join("\n", problems));
        }
        return new Tree(names, plugins);
    }

    /**
     * The name of {@code appCrate}'s {@code cdylib} target, whose file is {@code lib<name>.so}.
     *
     * @param manifest the app's manifest, named in a failure
     * @param appCrate {@code app.rust.crate}
     * @throws GradleException when the crate or its {@code cdylib} target is missing
     */
    String libraryName(File manifest, String appCrate) {
        Map<?, ?> pkg = packagesById.get(member(manifest, appCrate));
        if (!(pkg.get("targets") instanceof List<?> targets)) {
            throw unexpectedShape(manifest);
        }
        for (Object target : targets) {
            if (target instanceof Map<?, ?> fields
                    && fields.get("kind") instanceof List<?> kinds
                    && kinds.contains("cdylib")) {
                if (!(fields.get("name") instanceof String name)
                        || !LIBRARY_NAME.matcher(name).matches()) {
                    throw new GradleException(
                            FailureMessage.of(
                                    manifest,
                                    AppManifest.RUST_CRATE,
                                    "cargo metadata names the crate's cdylib with characters"
                                            + " other than letters, digits and underscores"));
                }
                return name;
            }
        }
        throw new GradleException(
                FailureMessage.of(
                        manifest,
                        AppManifest.RUST_CRATE,
                        "the crate has no cdylib target; an app crate is a cdylib that uses"
                                + " framebind_android::app!"));
    }

    /** Without {@code start} itself. */
    private SortedSet<String> reachedFrom(File manifest, String start) {
        SortedSet<String> reached = new TreeSet<>();
        Deque<String> queue = new ArrayDeque<>(List.of(start));
        while (!queue.isEmpty()) {
            List<?> deps = depsById.get(queue.pop());
            if (deps == null) {
                throw unexpectedShape(manifest);
            }
            for (Object dep : deps) {
                String pkg = normalDependency(manifest, dep);
                if (pkg == null) {
                    continue;
                }
                if (!packagesById.containsKey(pkg)) {
                    throw unexpectedShape(manifest);
                }
                if (!pkg.equals(start) && reached.add(pkg)) {
                    queue.push(pkg);
                }
            }
        }
        return reached;
    }

    /**
     * The package id of a normal dependency, or null for another kind. An entry of an unknown form
     * fails, since it could hide a plugin crate.
     */
    private static String normalDependency(File manifest, Object dep) {
        if (!(dep instanceof Map<?, ?> fields)
                || !(fields.get("pkg") instanceof String pkg)
                || !(fields.get("dep_kinds") instanceof List<?> kinds)) {
            throw unexpectedShape(manifest);
        }
        boolean normal = false;
        for (Object kind : kinds) {
            if (!(kind instanceof Map<?, ?> entry) || !entry.containsKey("kind")) {
                throw unexpectedShape(manifest);
            }
            normal |= entry.get("kind") == null;
        }
        return normal ? pkg : null;
    }

    /** The package id of the workspace member {@code appCrate}. */
    private String member(File manifest, String appCrate) {
        String found = null;
        for (String id : members) {
            if (appCrate.equals(name(id))) {
                found = id;
            }
        }
        if (found == null) {
            throw new GradleException(
                    FailureMessage.of(
                            manifest,
                            AppManifest.RUST_CRATE,
                            "no member of the workspace at app.rust.workspace has this name"));
        }
        return found;
    }

    private static GradleException unexpectedShape(File manifest) {
        return new GradleException(
                FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, SHAPE));
    }

    private String name(String id) {
        Map<?, ?> pkg = packagesById.get(id);
        return pkg == null ? null : String.valueOf(pkg.get("name"));
    }

    private static boolean readPackages(
            File manifest, Object value, Map<String, Map<?, ?>> packages) {
        if (!(value instanceof List<?> list)) {
            return false;
        }
        for (Object item : list) {
            if (!(item instanceof Map<?, ?> pkg)
                    || !(pkg.get("id") instanceof String id)
                    || !(pkg.get("name") instanceof String)
                    || !(pkg.get("manifest_path") instanceof String)) {
                return false;
            }
            if (packages.put(id, pkg) != null) {
                throw new GradleException(
                        FailureMessage.of(
                                manifest,
                                AppManifest.RUST_WORKSPACE,
                                "cargo metadata printed two packages with one id"));
            }
        }
        return true;
    }

    private static boolean readStrings(Object value, List<String> strings) {
        if (!(value instanceof List<?> list)) {
            return false;
        }
        for (Object item : list) {
            if (!(item instanceof String text)) {
                return false;
            }
            strings.add(text);
        }
        return true;
    }

    private static boolean readNodes(Object value, Map<String, List<?>> deps) {
        if (!(value instanceof List<?> list)) {
            return false;
        }
        for (Object item : list) {
            if (!(item instanceof Map<?, ?> node)
                    || !(node.get("id") instanceof String id)
                    || !(node.get("deps") instanceof List<?> nodeDeps)) {
                return false;
            }
            deps.put(id, nodeDeps);
        }
        return true;
    }
}
