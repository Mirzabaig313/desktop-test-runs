package dev.framebind.gradle;

import java.util.ArrayList;
import java.util.List;

/**
 * Writes the output of {@code cargo metadata} with the fields that the plugin reads. {@code
 * cargo-metadata/framebind.json} is a real one.
 */
final class CargoJson {
    private final List<String> packages = new ArrayList<>();
    private final List<String> nodes = new ArrayList<>();
    private final List<String> members = new ArrayList<>();

    /** A package that {@code app.rust.crate} may name. */
    CargoJson member(String name) {
        members.add(quote(id(name)));
        return this;
    }

    /**
     * A package. {@code metadata} is JSON or {@code null}. A dependency is written {@code name},
     * {@code name:dev}, {@code name:build} or, for one platform, {@code name@target}.
     */
    CargoJson pkg(String name, String metadata, String... dependencies) {
        return pkgVersion(name, "0.1.0", metadata, dependencies);
    }

    /** A package of another version. A dependency on it is written {@code name#version}. */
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

    /** Gives the package {@code name} a target of {@code kind}. */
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

    /** The metadata of a valid plugin on {@code channel}. */
    static String plugin(String channel) {
        return framebind(
                "\"kind\":\"plugin\",\"channel\":"
                        + quote(channel)
                        + ",\"sensitive\":false,\"max-message\":1048576");
    }

    /** Metadata with {@code fields} in its {@code framebind} table. */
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
