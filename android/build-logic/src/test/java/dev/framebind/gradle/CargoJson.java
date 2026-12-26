package dev.framebind.gradle;

import java.util.ArrayList;
import java.util.List;

/**
 * Writes {@code cargo metadata --format-version 1} output in the shape cargo prints, holding only
 * the fields the plugin reads, for the walk and metadata cases. One real output is recorded in
 * {@code src/test/resources/cargo-metadata/framebind.json}.
 */
final class CargoJson {
    private final List<String> packages = new ArrayList<>();
    private final List<String> nodes = new ArrayList<>();
    private final List<String> members = new ArrayList<>();

    /** A workspace member: a package that {@code app.rust.crate} may name. */
    CargoJson member(String name) {
        members.add(quote(id(name)));
        return this;
    }

    /**
     * A package with its {@code [package.metadata]} as JSON ({@code null} for none) and its
     * dependencies, each written {@code name} (normal), {@code name:dev} or {@code name:build}, or
     * {@code name@target} (normal, for one platform).
     */
    CargoJson pkg(String name, String metadata, String... dependencies) {
        return pkgVersion(name, "0.1.0", metadata, dependencies);
    }

    /**
     * A package of another version than {@code 0.1.0}, at {@code /ws/<name>-<version>}; a
     * dependency on it is written {@code name#version}.
     */
    CargoJson pkgVersion(String name, String version, String metadata, String... dependencies) {
        String folder = version.equals("0.1.0") ? name : name + "-" + version;
        packages.add(
                "{\"name\":"
                        + quote(name)
                        + ",\"version\":"
                        + quote(version)
                        + ",\"id\":"
                        + quote(id(name, version))
                        + ",\"manifest_path\":"
                        + quote("/ws/" + folder + "/Cargo.toml")
                        + ",\"metadata\":"
                        + (metadata == null ? "null" : metadata)
                        + ",\"targets\":[]}");
        List<String> deps = new ArrayList<>();
        for (String dependency : dependencies) {
            deps.add(dep(dependency));
        }
        nodes.add(
                "{\"id\":"
                        + quote(id(name, version))
                        + ",\"deps\":["
                        + String.join(",", deps)
                        + "]}");
        return this;
    }

    /** Gives the package {@code name} (version {@code 0.1.0}) one target of {@code kind}. */
    CargoJson library(String name, String targetName, String kind) {
        String marker = "{\"name\":" + quote(name) + ",\"version\":\"0.1.0\"";
        for (int index = 0; index < packages.size(); index++) {
            if (packages.get(index).startsWith(marker)) {
                packages.set(
                        index,
                        packages.get(index)
                                .replace(
                                        "\"targets\":[]",
                                        "\"targets\":[{\"name\":"
                                                + quote(targetName)
                                                + ",\"kind\":["
                                                + quote(kind)
                                                + "],\"crate_types\":["
                                                + quote(kind)
                                                + "]}]"));
            }
        }
        return this;
    }

    /** {@code [package.metadata.framebind]} of a valid plugin on {@code channel}. */
    static String plugin(String channel) {
        return framebind(
                "\"kind\":\"plugin\",\"channel\":"
                        + quote(channel)
                        + ",\"sensitive\":false,\"max-message\":1048576");
    }

    /** {@code [package.metadata]} holding a {@code framebind} table with {@code fields}. */
    static String framebind(String fields) {
        return "{\"framebind\":{" + fields + "}}";
    }

    String build() {
        return "{\"packages\":["
                + String.join(",", packages)
                + "],\"workspace_members\":["
                + String.join(",", members)
                + "],\"resolve\":{\"nodes\":["
                + String.join(",", nodes)
                + "]},\"version\":1,\"workspace_root\":\"/ws\"}";
    }

    private static String dep(String spec) {
        String name = spec;
        String kind = "null";
        String target = "null";
        String version = "0.1.0";
        if (spec.contains("#")) {
            name = spec.substring(0, spec.indexOf('#'));
            version = spec.substring(spec.indexOf('#') + 1);
        } else if (spec.contains(":")) {
            name = spec.substring(0, spec.indexOf(':'));
            kind = quote(spec.substring(spec.indexOf(':') + 1));
        } else if (spec.contains("@")) {
            name = spec.substring(0, spec.indexOf('@'));
            target = quote(spec.substring(spec.indexOf('@') + 1));
        }
        return "{\"name\":"
                + quote(name.replace('-', '_'))
                + ",\"pkg\":"
                + quote(id(name, version))
                + ",\"dep_kinds\":[{\"kind\":"
                + kind
                + ",\"target\":"
                + target
                + "}]}";
    }

    private static String id(String name) {
        return id(name, "0.1.0");
    }

    private static String id(String name, String version) {
        String folder = version.equals("0.1.0") ? name : name + "-" + version;
        return "path+file:///ws/" + folder + "#" + name + "@" + version;
    }

    private static String quote(String text) {
        return "\"" + text + "\"";
    }
}
