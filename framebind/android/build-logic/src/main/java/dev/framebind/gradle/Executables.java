package dev.framebind.gradle;

import java.io.File;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.gradle.api.GradleException;

/**
 * Finds the tools that the plugin runs. A task has the {@code PATH} of the shell that started the
 * Gradle daemon and not of the one that runs the build, so the usual install folder is searched
 * too. Only absolute {@code PATH} entries count. Android apps are built on macOS and Linux only.
 *
 * <p>The Cargo workspace is trusted like the build file: its {@code .cargo/config.toml} and {@code
 * rust-toolchain.toml} apply.
 */
final class Executables {
    private Executables() {}

    /**
     * The environment for every {@code cargo} run. {@code PATH} starts with {@code cargo}'s folder,
     * where {@code cargo-ndk} is. {@code RUSTUP_AUTO_INSTALL=0} keeps rustup (1.28 and later) from
     * downloading a toolchain during a build.
     */
    static Map<String, String> cargoEnvironment(File cargo) {
        return cargoEnvironment(cargo, System.getenv("PATH"));
    }

    /**
     * {@code path} is the inherited {@code PATH} or null. Its relative entries are left out: they
     * would resolve inside the Cargo workspace, where a committed file could take a tool's place.
     */
    static Map<String, String> cargoEnvironment(File cargo, String path) {
        StringBuilder childPath = new StringBuilder(cargo.getParent());
        if (path != null) {
            for (String folder : path.split(File.pathSeparator)) {
                if (new File(folder).isAbsolute()) {
                    childPath.append(File.pathSeparator).append(folder);
                }
            }
        }
        Map<String, String> environment = new LinkedHashMap<>();
        environment.put("PATH", childPath.toString());
        environment.put("RUSTUP_AUTO_INSTALL", "0");
        return environment;
    }

    /**
     * Whether an inherited variable would change what is built. Every {@code cargo} run goes
     * without them, so that the developer's shell makes no difference.
     */
    static boolean isInheritedBuildFlag(String name) {
        return INHERITED_BUILD_FLAGS.contains(name)
                || isBuildScriptVariable(name)
                || name.startsWith("CARGO_NDK_")
                || (name.startsWith("CARGO_TARGET_")
                        && (name.endsWith("_RUSTFLAGS") || name.endsWith("_LINKER")));
    }

    static void removeInheritedBuildFlags(Map<String, ?> environment) {
        environment.keySet().removeIf(Executables::isInheritedBuildFlag);
    }

    /** Kills {@code process} and what it started, and waits for it. */
    static void killAndWait(Process process) throws InterruptedException {
        killTree(process).waitFor();
    }

    /**
     * Kills {@code process} and what it started, without waiting. The children are listed first,
     * since they cannot be found once their parent has gone.
     */
    static Process killTree(Process process) {
        List<ProcessHandle> children = process.descendants().toList();
        children.forEach(ProcessHandle::destroyForcibly);
        return process.destroyForcibly();
    }

    private static final Set<String> INHERITED_BUILD_FLAGS =
            Set.of(
                    "RUSTFLAGS",
                    "RUSTDOCFLAGS",
                    "CARGO_ENCODED_RUSTFLAGS",
                    "RUSTC_WRAPPER",
                    "RUSTC_WORKSPACE_WRAPPER",
                    "CARGO_BUILD_RUSTFLAGS");

    /**
     * Variables that change what a build script compiles or links. The app's manifest may not set
     * them either ({@link ManifestValidator}).
     */
    private static final List<String> BUILD_SCRIPT_VARIABLES =
            List.of(
                    // Adds library folders for clang and the linker.
                    "LIBRARY_PATH",
                    // Add header folders for clang.
                    "CPATH",
                    "C_INCLUDE_PATH",
                    "CPLUS_INCLUDE_PATH",
                    // A program that the pkg-config crate runs.
                    "PKG_CONFIG",
                    // A file that bash runs before any script.
                    "BASH_ENV");

    static boolean isBuildScriptVariable(String name) {
        return BUILD_SCRIPT_VARIABLES.contains(name)
                || BUILD_SCRIPT_VARIABLE_PREFIXES.stream().anyMatch(name::startsWith);
    }

    private static final List<String> BUILD_SCRIPT_VARIABLE_PREFIXES =
            List.of(
                    // Choose the libraries that pkg-config finds.
                    "PKG_CONFIG_",
                    // The pkg-config crate also reads its variables with these prefixes.
                    "TARGET_PKG_CONFIG",
                    "HOST_PKG_CONFIG",
                    // Choose the OpenSSL that openssl-sys links.
                    "OPENSSL_");

    /**
     * {@code cargo-ndk} beside {@code cargo}. One from elsewhere could be of another version.
     *
     * @throws GradleException when it is not there
     */
    static File cargoNdk(File manifest, File cargo) {
        File candidate = new File(cargo.getParentFile(), "cargo-ndk");
        if (candidate.isFile() && candidate.canExecute()) {
            return candidate.getAbsoluteFile();
        }
        throw new GradleException(
                FailureMessage.of(
                        manifest,
                        AppManifest.RUST_WORKSPACE,
                        "cargo-ndk not found in the folder of cargo, where the Cargo build runs it"
                                + " from; install it there (cargo install cargo-ndk --locked"
                                + " --version 4.1.2)"));
    }

    /** {@code cargo} from the daemon's {@code PATH}, or from {@code $HOME/.cargo/bin}. */
    static File cargo(File manifest) {
        // As the shell sets it. The JVM's user.home comes from the account.
        String home = System.getenv("HOME");
        if (home == null || home.isEmpty()) {
            home = System.getProperty("user.home");
        }
        return cargo(manifest, System.getenv("PATH"), home == null ? null : new File(home));
    }

    /** The NDK's {@code llvm-nm}. A failure names {@code ndkVersion} in the build file. */
    static File llvmNm(File buildFile, File ndk) {
        return ndkTool(
                buildFile,
                "ndkVersion",
                ndk,
                "llvm-nm",
                "the build needs to check the library's JNI entry point");
    }

    /** The NDK's {@code llvm-readelf}. A failure names {@code ndkVersion} in the build file. */
    static File llvmReadelf(File buildFile, File ndk) {
        return ndkTool(
                buildFile,
                "ndkVersion",
                ndk,
                "llvm-readelf",
                "the build needs to check the library's alignment for 16 KB memory pages");
    }

    /**
     * A tool from {@code toolchains/llvm/prebuilt/<host>/bin}.
     *
     * @param buildFile the module's build file, named in the failure
     * @param key the key that the failure names
     * @param ndk the NDK's folder
     * @param name the tool's file name
     * @param need who needs the tool and for what, to follow "which" in the failure
     * @throws GradleException when the NDK has no such tool
     */
    static File ndkTool(File buildFile, String key, File ndk, String name, String need) {
        File[] hosts = new File(ndk, "toolchains/llvm/prebuilt").listFiles(File::isDirectory);
        if (hosts != null) {
            Arrays.sort(hosts);
            for (File host : hosts) {
                File candidate = new File(host, "bin/" + name);
                if (candidate.isFile() && candidate.canExecute()) {
                    return candidate.getAbsoluteFile();
                }
            }
        }
        throw new GradleException(
                FailureMessage.of(
                        buildFile,
                        key,
                        "no "
                                + name
                                + " under the NDK's toolchains/llvm/prebuilt/*/bin, which "
                                + need
                                + "; install NDK "
                                + FramebindAppPlugin.NDK_VERSION));
    }

    /** {@code path} is a {@code PATH} value and {@code home} a home folder. Either can be null. */
    static File cargo(File manifest, String path, File home) {
        if (path != null) {
            for (String folder : path.split(File.pathSeparator)) {
                File candidate = new File(folder, "cargo");
                // A relative or empty entry resolves against the daemon's working folder, where a
                // committed `cargo` could be.
                if (new File(folder).isAbsolute() && candidate.isFile() && candidate.canExecute()) {
                    return candidate.getAbsoluteFile();
                }
            }
        }
        if (home != null) {
            File candidate = new File(home, ".cargo/bin/cargo");
            if (candidate.isFile() && candidate.canExecute()) {
                return candidate.getAbsoluteFile();
            }
        }
        throw new GradleException(
                FailureMessage.of(
                        manifest,
                        AppManifest.RUST_WORKSPACE,
                        "cargo not found in the Gradle daemon's PATH or in ~/.cargo/bin; run"
                                + " ./gradlew --stop, then build again from a shell where cargo"
                                + " runs"));
    }
}
