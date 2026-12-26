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
 * The output of {@code cargo metadata --format-version 1}: the workspace's members, every
 * package, and the resolved dependency graph. {@code JsonSlurper} comes with Gradle's own Groovy,
 * so the plugin needs no JSON library.
 */
final class CargoMetadata {
    private static final String SHAPE =
            "cargo metadata printed JSON without the fields of format version 1 (packages,"
                    + " workspace_members, resolve.nodes)";

    /** A library name that is safe in a file name: {@code lib<name>.so}. */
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
     * The packages reached from the app's crate through normal dependencies.
     *
     * @param packageNames the names of every package reached, the app's crate excluded
     * @param plugins the plugin crates among them, by name
     */
    record Tree(SortedSet<String> packageNames, SortedMap<String, PluginCrate> plugins) {}

    /**
     * Parses {@code cargo metadata}'s output.
     *
     * @param manifest the app's manifest, named in a failure
     * @param json the output
     * @return the parsed output
     * @throws GradleException when it is not JSON, or not of format version 1's shape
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
            // The parser recurses per level of nesting; CargoRun bounds the output's size, not its
            // depth.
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
            throw new GradleException(
                    FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, SHAPE));
        }
        return new CargoMetadata(packages, members, deps);
    }

    /**
     * Walks the normal dependencies of {@code appCrate}, on every platform and transitively. Dev
     * and build dependencies are not part of the library, so they are not followed.
     *
     * @param manifest the app's manifest, named in a failure
     * @param appCrate {@code app.rust.crate}
     * @return the packages reached and the plugin crates among them
     * @throws GradleException when the crate is no member of the workspace, the graph is not of the
     *     expected shape, or a reached package's {@code [package.metadata.framebind]} is at fault
     */
    Tree walk(File manifest, String appCrate) {
        String start = null;
        for (String id : members) {
            if (appCrate.equals(name(id))) {
                start = id;
            }
        }
        if (start == null) {
            throw new GradleException(
                    FailureMessage.of(
                            manifest,
                            AppManifest.RUST_CRATE,
                            "no member of the workspace at app.rust.workspace has this name"));
        }
        SortedSet<String> names = new TreeSet<>();
        SortedMap<String, PluginCrate> plugins = new TreeMap<>();
        Map<String, File> pluginFiles = new HashMap<>();
        Map<String, String> channelHolders = new HashMap<>();
        List<String> problems = new ArrayList<>();
        // Sorted ids: the walk's result and its messages do not depend on hash order.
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
     * The name of the {@code cdylib} target of the workspace member {@code appCrate}: the
     * library's file is {@code lib<name>.so}. Cargo prints the name with dashes already turned into
     * underscores.
     *
     * @param manifest the app's manifest, named in a failure
     * @param appCrate {@code app.rust.crate}
     * @return the library's name
     * @throws GradleException when the crate is no member, has no {@code cdylib} target, or the
     *     target's name is not letters, digits and underscores
     */
    String libraryName(File manifest, String appCrate) {
        Map<?, ?> pkg = null;
        for (String id : members) {
            if (appCrate.equals(name(id))) {
                pkg = packagesById.get(id);
            }
        }
        if (pkg == null) {
            throw new GradleException(
                    FailureMessage.of(
                            manifest,
                            AppManifest.RUST_CRATE,
                            "no member of the workspace at app.rust.workspace has this name"));
        }
        if (!(pkg.get("targets") instanceof List<?> targets)) {
            throw new GradleException(
                    FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, SHAPE));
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

    /**
     * Every package reached from {@code start} through normal dependencies, {@code start}
     * excluded.
     */
    private SortedSet<String> reachedFrom(File manifest, String start) {
        SortedSet<String> reached = new TreeSet<>();
        Deque<String> queue = new ArrayDeque<>(List.of(start));
        while (!queue.isEmpty()) {
            List<?> deps = depsById.get(queue.pop());
            if (deps == null) {
                throw new GradleException(
                    FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, SHAPE));
            }
            for (Object dep : deps) {
                String pkg = normalDependency(manifest, dep);
                if (pkg == null) {
                    continue;
                }
                if (!packagesById.containsKey(pkg)) {
                    throw new GradleException(
                    FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, SHAPE));
                }
                if (!pkg.equals(start) && reached.add(pkg)) {
                    queue.push(pkg);
                }
            }
        }
        return reached;
    }

    /**
     * The dependency's package id when one of its kinds is normal ({@code kind} null), else null.
     * An entry of another shape fails: skipping it could hide a plugin crate.
     */
    private static String normalDependency(File manifest, Object dep) {
        if (!(dep instanceof Map<?, ?> fields)
                || !(fields.get("pkg") instanceof String pkg)
                || !(fields.get("dep_kinds") instanceof List<?> kinds)) {
            throw new GradleException(
                    FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, SHAPE));
        }
        boolean normal = false;
        for (Object kind : kinds) {
            if (!(kind instanceof Map<?, ?> entry) || !entry.containsKey("kind")) {
                throw new GradleException(
                    FailureMessage.of(manifest, AppManifest.RUST_WORKSPACE, SHAPE));
            }
            normal |= entry.get("kind") == null;
        }
        return normal ? pkg : null;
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
