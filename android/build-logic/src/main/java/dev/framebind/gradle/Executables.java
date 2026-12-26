package dev.framebind.gradle;

import java.io.File;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.gradle.api.GradleException;

/**
 * Finds the tools the plugin runs: {@code cargo} and the NDK's {@code llvm-nm} and
 * {@code llvm-readelf}. A task runs in the Gradle daemon, whose {@code PATH} is the one of the
 * shell that started it, not of the shell that runs the build; so the lookup also tries the tools'
 * usual install folder and returns an absolute path. Only absolute {@code PATH} entries are
 * searched. There is no {@code cargo.exe} lookup: the framework builds Android on macOS and Linux.
 *
 * <p>The app's Cargo workspace folder is trusted as its build file is: {@code cargo} reads
 * {@code .cargo/config.toml} in the workspace and every folder above it, and the rustup shim reads
 * the workspace's {@code rust-toolchain.toml}, which can name the toolchain that runs. The shim
 * never installs that toolchain during the build ({@link #cargoEnvironment}).
 */
final class Executables {
    private Executables() {}

    /**
     * The environment every {@code cargo} run of the plugin sets: {@code PATH} with
     * {@code cargo}'s folder first, so the tools beside it ({@code cargo-ndk}) are found, and
     * {@code RUSTUP_AUTO_INSTALL=0}, so the rustup shim refuses a toolchain that
     * {@code rust-toolchain.toml} names and the machine lacks instead of downloading it during the
     * build (rustup 1.28 and later; checked with rustup 1.29.3, 2026-11-19).
     *
     * @param cargo the absolute path of {@code cargo}
     * @return the variables, in the order to set them
     */
    static Map<String, String> cargoEnvironment(File cargo) {
        return cargoEnvironment(cargo, System.getenv("PATH"));
    }

    /**
     * {@link #cargoEnvironment(File)} with {@code path} as the inherited {@code PATH}. Only its
     * absolute entries are passed on: a relative or empty entry resolves against the folder a
     * tool runs in, the Cargo workspace, where a committed executable could sit.
     *
     * @param cargo the absolute path of {@code cargo}
     * @param path the inherited {@code PATH}, or null
     * @return the variables, in the order to set them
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
     * Whether {@code name} is an inherited variable removed from every {@code cargo} run's
     * environment, so a developer's shell cannot change what is built: {@code RUSTFLAGS},
     * {@code RUSTDOCFLAGS}, {@code CARGO_ENCODED_RUSTFLAGS}, {@code RUSTC_WRAPPER},
     * {@code RUSTC_WORKSPACE_WRAPPER}, {@code CARGO_BUILD_RUSTFLAGS}, and each
     * {@code CARGO_TARGET_<triple>_RUSTFLAGS} and {@code CARGO_TARGET_<triple>_LINKER}, every
     * {@code CARGO_NDK_*}, which would change cargo-ndk's platform level or the files it copies,
     * and the variables that change what a build script compiles or links: the compiler's search
     * paths, {@code pkg-config}'s, OpenSSL's and {@code BASH_ENV}
     * ({@link #BUILD_SCRIPT_VARIABLES}).
     * The workspace's {@code .cargo/config.toml} still applies; it is trusted as the build file is.
     *
     * @param name a variable's name
     * @return whether to remove it
     */
    static boolean isInheritedBuildFlag(String name) {
        return INHERITED_BUILD_FLAGS.contains(name)
                || isBuildScriptVariable(name)
                || name.startsWith("CARGO_NDK_")
                || (name.startsWith("CARGO_TARGET_")
                        && (name.endsWith("_RUSTFLAGS") || name.endsWith("_LINKER")));
    }

    /**
     * Removes each variable {@link #isInheritedBuildFlag} names from a run's environment.
     *
     * @param environment the environment the run starts with, changed in place
     */
    static void removeInheritedBuildFlags(Map<String, ?> environment) {
        environment.keySet().removeIf(Executables::isInheritedBuildFlag);
    }

    /**
     * Kills {@code process} and the processes it started, then waits until {@code process} has
     * ended, so no tool outlives the run that started it.
     *
     * @param process the process
     * @throws InterruptedException when the wait is interrupted
     */
    static void killAndWait(Process process) throws InterruptedException {
        killTree(process).waitFor();
    }

    /**
     * Kills the processes {@code process} started (cargo's {@code rustc} probe, a credential
     * helper), then {@code process} itself, without waiting. The children are listed first: once
     * their parent is gone they are no longer its descendants.
     *
     * @param process the process
     * @return {@code process}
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
     * Inherited variables that change what a build script compiles or links, removed from every
     * {@code cargo} run; the app's manifest may not set them either ({@code ManifestValidator}).
     */
    private static final List<String> BUILD_SCRIPT_VARIABLES =
            List.of(
                    // clang and the linker add its folders to the library search path.
                    "LIBRARY_PATH",
                    // clang adds their folders to the header search path.
                    "CPATH",
                    "C_INCLUDE_PATH",
                    "CPLUS_INCLUDE_PATH",
                    // The pkg-config crate runs the program this names.
                    "PKG_CONFIG",
                    // bash sources this file before any script a build script starts with bash.
                    "BASH_ENV");

    /**
     * Whether {@code name} is one of {@link #BUILD_SCRIPT_VARIABLES} or starts with one of
     * {@link #BUILD_SCRIPT_VARIABLE_PREFIXES}.
     *
     * @param name a variable's name
     * @return whether it changes what a build script compiles or links
     */
    static boolean isBuildScriptVariable(String name) {
        return BUILD_SCRIPT_VARIABLES.contains(name)
                || BUILD_SCRIPT_VARIABLE_PREFIXES.stream().anyMatch(name::startsWith);
    }

    /** Prefixes of {@link #BUILD_SCRIPT_VARIABLES}' kind. */
    private static final List<String> BUILD_SCRIPT_VARIABLE_PREFIXES =
            List.of(
                    // pkg-config's search path, sysroot and cross-compiling switch, which pick the
                    // libraries a -sys crate links (PKG_CONFIG_PATH, PKG_CONFIG_SYSROOT_DIR, and
                    // the per-target PKG_CONFIG_PATH_<target> forms).
                    "PKG_CONFIG_",
                    // The pkg-config crate's TARGET_ and HOST_ forms of the same variables
                    // (TARGET_PKG_CONFIG_PATH, HOST_PKG_CONFIG).
                    "TARGET_PKG_CONFIG",
                    "HOST_PKG_CONFIG",
                    // openssl-sys's OPENSSL_DIR, OPENSSL_LIB_DIR and OPENSSL_STATIC pick the
                    // OpenSSL it links.
                    "OPENSSL_");

    /**
     * {@code cargo-ndk} in the folder of {@code cargo}, which the Cargo build puts first on its
     * {@code PATH}; one found elsewhere would be an unknown version.
     *
     * @param manifest the app's manifest, named in the failure
     * @param cargo the absolute path of {@code cargo}
     * @return the absolute path of {@code cargo-ndk}
     * @throws GradleException when that folder has no executable {@code cargo-ndk}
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

    /**
     * {@code cargo} from the daemon's {@code PATH}, then from {@code $HOME/.cargo/bin}.
     *
     * @param manifest the app's manifest, named in the failure
     * @return the absolute path of {@code cargo}
     * @throws GradleException when neither place has it
     */
    static File cargo(File manifest) {
        // $HOME as the shell sets it; the JVM's user.home comes from the account, not the shell.
        String home = System.getenv("HOME");
        if (home == null || home.isEmpty()) {
            home = System.getProperty("user.home");
        }
        return cargo(manifest, System.getenv("PATH"), home == null ? null : new File(home));
    }

    /**
     * The NDK's {@code llvm-nm}, which the build needs to check the library's JNI entry point.
     *
     * @param buildFile the module's build file, named with {@code ndkVersion} in the failure
     * @param ndk the NDK's folder (AGP's, for the module's {@code ndkVersion})
     * @return the absolute path of {@code llvm-nm}
     * @throws GradleException when the NDK has none
     */
    static File llvmNm(File buildFile, File ndk) {
        return ndkTool(
                buildFile,
                "ndkVersion",
                ndk,
                "llvm-nm",
                "the build needs to check the library's JNI entry point");
    }

    /**
     * The NDK's {@code llvm-readelf}, which the build needs to check the library's alignment for
     * 16 KB memory pages.
     *
     * @param buildFile the module's build file, named with {@code ndkVersion} in the failure
     * @param ndk the NDK's folder (AGP's, for the module's {@code ndkVersion})
     * @return the absolute path of {@code llvm-readelf}
     * @throws GradleException when the NDK has none
     */
    static File llvmReadelf(File buildFile, File ndk) {
        return ndkTool(
                buildFile,
                "ndkVersion",
                ndk,
                "llvm-readelf",
                "the build needs to check the library's alignment for 16 KB memory pages");
    }

    /**
     * {@code toolchains/llvm/prebuilt/<host>/bin/<name>} under the NDK, the first host folder in
     * name order that has an executable one.
     *
     * @param buildFile the module's build file, named in the failure
     * @param key the key the failure names
     * @param ndk the NDK's folder
     * @param name the tool's file name
     * @param need who needs the tool and for what, after "which" in the failure
     * @return the absolute path of the tool
     * @throws GradleException when the NDK has none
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

    /**
     * {@code cargo} from {@code path}, then from {@code <home>/.cargo/bin}.
     *
     * @param manifest the app's manifest, named in the failure
     * @param path a {@code PATH} value, or null
     * @param home a home folder, or null
     * @return the absolute path of {@code cargo}
     * @throws GradleException when neither place has an executable {@code cargo}
     */
    static File cargo(File manifest, String path, File home) {
        if (path != null) {
            for (String folder : path.split(File.pathSeparator)) {
                File candidate = new File(folder, "cargo");
                // A relative entry (".", "bin") resolves against the daemon's working folder,
                // where a committed `cargo` could sit: skipped. An empty entry is relative too.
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
