//! One test per `fail` row with its fix line, the warnings, and the report's exit.

use super::{Machine, SERIAL, assert_fails_with};
use crate::arguments::DoctorOptions;
use crate::doctor::checks::{cargo_ndk_version, jdk_major};
use crate::doctor::{Check, Level, run};
use crate::exit::Outcome;
use crate::pins::{FRAMEWORK_VERSION, NDK_VERSION};
use crate::system::Os;
use crate::system::fake::RunMode;

const UNIX: [Os; 2] = [Os::MacOs, Os::Linux];

#[test]
fn no_rustup_fails_with_the_install_hint() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.fake.remove(&rustup);
    let report = machine.report(true);
    assert_fails_with(
        report.row(Check::Rustup),
        "Install Rust from https://rustup.rs, then open a new terminal",
    );
    for check in [Check::Toolchain, Check::Targets] {
        let row = report.row(check);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert_eq!(row.fix, None);
    }
}

#[test]
fn a_missing_toolchain_fails_with_its_install_line() {
    let mut machine = Machine::healthy(Os::Linux);
    let rustup = machine.rustup();
    machine.answer(&rustup, &["toolchain", "list"], 0, "stable-x86_64\n", "");
    let report = machine.report(true);
    assert_fails_with(
        report.row(Check::Toolchain),
        "rustup toolchain install 1.101.0",
    );
    assert_eq!(report.row(Check::Targets).level, Level::Warn);
    assert_eq!(report.row(Check::CargoNdk).level, Level::Warn);
}

#[test]
fn a_prefix_toolchain_name_does_not_match() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.answer(
        &rustup,
        &["toolchain", "list"],
        0,
        "1.100.01-x\n1.1000.0\n",
        "",
    );
    assert_eq!(
        machine.report(true).row(Check::Toolchain).level,
        Level::Fail
    );
}

#[test]
fn a_missing_android_target_fails_with_target_add() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.answer(
        &rustup,
        &["target", "list", "--installed", "--toolchain", "1.101.0"],
        0,
        "aarch64-linux-android\n",
        "",
    );
    assert_fails_with(
        machine.report(true).row(Check::Targets),
        "rustup target add --toolchain 1.101.0 x86_64-linux-android",
    );
}

#[test]
fn the_app_channel_names_the_toolchain() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("rust-toolchain.toml"),
        b"[toolchain]\nchannel = \"1.99.0\"\n",
    );
    let report = machine.report(true);
    let row = report.row(Check::Toolchain);
    assert_fails_with(
        row,
        "Install the toolchain the app's rust-toolchain.toml names, or set channel = \"1.101.0\" \
         in it",
    );
    assert_eq!(
        row.found,
        "the channel the app's rust-toolchain.toml names is not installed"
    );
    assert!(!report.render().contains("1.99.0"), "{}", report.render());
}

#[test]
fn an_unreadable_app_channel_fails() {
    for text in [
        "[toolchain]\n",
        "[toolchain]\nchannel = \"a secret\"\n",
        "[toolchain]\nchannel = \"\"\n",
        "[toolchain]\nchannel = \"secret\\\\x\"\n",
        "[toolchain]\nchannel = secret\n",
    ] {
        let mut machine = Machine::healthy(Os::MacOs);
        let app = machine.enter_app();
        machine
            .fake
            .file(&app.join("rust-toolchain.toml"), text.as_bytes());
        let report = machine.report(true);
        assert_fails_with(
            report.row(Check::Toolchain),
            "Set channel = \"1.101.0\" in the app's rust-toolchain.toml",
        );
        assert!(!report.render().contains("secret"), "{}", report.render());
    }
}

#[test]
fn a_path_or_option_channel_is_not_read() {
    for channel in [
        "/tmp/x", "../x", "C:/x", "--force", "-x", ".x", "a/b", "x:y",
    ] {
        let mut machine = Machine::healthy(Os::MacOs);
        let app = machine.enter_app();
        machine.fake.file(
            &app.join("rust-toolchain.toml"),
            format!("[toolchain]\nchannel = \"{channel}\"\n").as_bytes(),
        );
        let report = machine.report(true);
        assert_eq!(
            report.row(Check::Toolchain).found,
            "the app's rust-toolchain.toml names no channel this tool reads",
            "{channel}"
        );
        assert_fails_with(
            report.row(Check::Toolchain),
            "Set channel = \"1.101.0\" in the app's rust-toolchain.toml",
        );
        // No rustup run carries the value.
        let carried = machine.fake.invocations().iter().any(|invocation| {
            invocation.arguments().iter().any(|word| word == channel)
                || invocation
                    .variables_set()
                    .iter()
                    .any(|(_, value)| value == channel)
        });
        assert!(!carried, "{channel}");
    }
}

#[test]
fn no_cargo_fails_with_the_cargo_hint() {
    let mut machine = Machine::healthy(Os::MacOs);
    let cargo = machine.cargo();
    machine.fake.remove(&cargo);
    let report = machine.report(true);
    assert_fails_with(
        report.row(Check::Cargo),
        "cargo is not in PATH or ~/.cargo/bin: open a new terminal after installing Rust",
    );
    assert_eq!(report.row(Check::CargoNdk).level, Level::Warn);
}

#[test]
fn a_missing_cargo_ndk_fails_with_install_line() {
    let mut machine = Machine::healthy(Os::Windows);
    let cargo_ndk = machine.tool(&machine.cargo_bin.clone(), "cargo-ndk");
    machine.fake.remove(&cargo_ndk);
    assert_fails_with(
        machine.report(true).row(Check::CargoNdk),
        "cargo install cargo-ndk --version 4.1.2 --locked",
    );
}

#[test]
fn another_cargo_ndk_version_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let cargo = machine.cargo();
    machine.answer(&cargo, &["ndk", "--version"], 0, "cargo-ndk 3.5.4\n", "");
    let report = machine.report(true);
    let row = report.row(Check::CargoNdk);
    assert_fails_with(row, "cargo install cargo-ndk --version 4.1.2 --locked");
    assert!(row.found.contains("3.5.4"), "{row:?}");
}

#[test]
fn cargo_ndk_version_reads_this_macs_form() {
    assert_eq!(
        cargo_ndk_version("cargo-ndk 4.1.2").as_deref(),
        Some("4.1.2")
    );
    assert_eq!(
        cargo_ndk_version("cargo ndk v10.20.30-beta").as_deref(),
        Some("10.20.30")
    );
    assert_eq!(cargo_ndk_version("cargo-ndk 4.1").as_deref(), None);
    assert_eq!(cargo_ndk_version("no version").as_deref(), None);
}

#[test]
fn jdk_major_reads_both_version_forms() {
    assert_eq!(
        jdk_major("openjdk version \"17.0.21.1\" 2026-11-17"),
        Some(17)
    );
    assert_eq!(jdk_major("java version \"1.8.0_391\""), Some(8));
    assert_eq!(jdk_major("openjdk version \"21\" 2023-09-19"), Some(21));
    assert_eq!(jdk_major("openjdk version \"17-ea\""), Some(17));
    assert_eq!(jdk_major("openjdk version 17"), None);
    assert_eq!(jdk_major("Picked up _JAVA_OPTIONS"), None);
}

#[test]
fn an_old_jdk_fails_with_the_jdk_hint() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        let java = machine.tool(&machine.tools_bin.clone(), "java");
        machine.answer(&java, &["-version"], 0, "", "java version \"1.8.0_391\"\n");
        let report = machine.report(true);
        let row = report.row(Check::Jdk);
        assert_eq!(row.level, Level::Fail, "{os:?}");
        assert_eq!(
            row.fix.as_deref(),
            Some(crate::doctor::hints::jdk(os).as_str())
        );
        assert!(
            row.found.contains('8') && !row.found.contains("391"),
            "{row:?}"
        );
    }
}

#[test]
fn no_java_fails_with_the_jdk_hint() {
    let mut machine = Machine::healthy(Os::Linux);
    let java = machine.tool(&machine.tools_bin.clone(), "java");
    machine.fake.remove(&java);
    let report = machine.report(true);
    assert_fails_with(
        report.row(Check::Jdk),
        &crate::doctor::hints::jdk(Os::Linux),
    );
    assert_eq!(report.row(Check::Jdk).found, "not found");
}

#[test]
fn an_unset_sdk_fails_with_the_sdk_hint() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        machine.fake.variable("ANDROID_HOME", "");
        let report = machine.report(true);
        let row = report.row(Check::Sdk);
        assert_eq!(row.level, Level::Fail, "{os:?}");
        assert_eq!(
            row.fix.as_deref(),
            Some(crate::doctor::hints::sdk(os).as_str())
        );
        for check in [Check::CommandLineTools, Check::Packages, Check::Licences] {
            assert_eq!(report.row(check).level, Level::Warn, "{check:?}");
        }
    }
}

#[test]
fn a_missing_sdk_folder_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let sdk = machine.sdk.clone();
    machine.fake.remove(&sdk);
    let row = machine.report(true).row(Check::Sdk).clone();
    assert_fails_with(&row, &crate::doctor::hints::sdk(Os::MacOs));
    assert_eq!(row.found, "the folder ANDROID_HOME names does not exist");
}

#[test]
fn a_relative_sdk_dir_fails_naming_the_key() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("android").join("local.properties"),
        b"sdk.dir=sdk\n",
    );
    let report = machine.report(true);
    let row = report.row(Check::Sdk);
    assert_eq!(row.level, Level::Fail);
    assert_eq!(
        row.found,
        "sdk.dir in local.properties is not an absolute path"
    );
    assert_eq!(row.fix.as_deref(), Some(crate::doctor::hints::sdk_dir()));
}

#[test]
fn sdk_dir_wins_over_android_home() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    let sdk = machine.sdk.clone();
    machine.fake.variable("ANDROID_HOME", "/nowhere");
    machine.fake.file(
        &app.join("android").join("local.properties"),
        format!("sdk.dir={}\n", sdk.display()).as_bytes(),
    );
    let report = machine.report(true);
    let row = report.row(Check::Sdk);
    assert_eq!(row.level, Level::Ok, "{}", report.render());
    assert_eq!(row.found, "from sdk.dir in local.properties");
}

#[test]
fn a_missing_ndk_fails_with_its_sdkmanager_line() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        let ndk = machine.sdk.join("ndk").join(NDK_VERSION);
        machine.fake.remove(&ndk);
        let report = machine.report(true);
        assert_fails_with(
            report.row(Check::Packages),
            &format!("sdkmanager \"ndk;{NDK_VERSION}\""),
        );
        assert_eq!(
            report.row(Check::CommandLineTools).level,
            Level::Ok,
            "{os:?}"
        );
    }
}

#[test]
fn another_ndk_revision_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let file = machine
        .sdk
        .join("ndk")
        .join(NDK_VERSION)
        .join("source.properties");
    machine.fake.file(&file, b"Pkg.Revision = 30.0.1\n");
    let report = machine.report(true);
    let row = report.row(Check::Packages);
    assert_fails_with(row, &format!("sdkmanager \"ndk;{NDK_VERSION}\""));
    assert!(row.found.contains("30.0.1"), "{row:?}");
}

#[test]
fn every_missing_package_joins_one_line() {
    let mut machine = Machine::healthy(Os::Linux);
    let sdk = machine.sdk.clone();
    machine
        .fake
        .remove(&sdk.join("platforms"))
        .remove(&sdk.join("build-tools"))
        .file(
            &sdk.join("platform-tools").join("source.properties"),
            b"Pkg.Desc=x\n",
        );
    assert_fails_with(
        machine.report(true).row(Check::Packages),
        "sdkmanager \"platforms;android-36\" \"build-tools;36.0.0\" \"platform-tools\"",
    );
}

#[test]
fn a_revision_value_is_never_printed_unshaped() {
    let mut machine = Machine::healthy(Os::MacOs);
    let file = machine
        .sdk
        .join("build-tools")
        .join("36.0.0")
        .join("source.properties");
    machine.fake.file(&file, b"Pkg.Revision=secret text\n");
    let report = machine.report(true);
    assert_eq!(report.row(Check::Packages).level, Level::Fail);
    assert!(!report.render().contains("secret"), "{}", report.render());
}

#[test]
fn licences_from_sdk_dir_print_no_path() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    let sdk = machine.sdk.clone();
    machine.fake.file(
        &app.join("android").join("local.properties"),
        format!("sdk.dir={}\n", sdk.display()).as_bytes(),
    );
    machine.fake.remove(&sdk.join("licenses"));
    let report = machine.report(true);
    assert_fails_with(report.row(Check::Licences), "sdkmanager --licenses");
    assert!(!report.render().contains(&sdk.display().to_string()));
}

#[test]
fn missing_licences_fail_with_the_licences_line() {
    let mut machine = Machine::healthy(Os::Windows);
    let sdk = machine.sdk.clone();
    machine.fake.remove(&sdk.join("licenses"));
    assert_fails_with(
        machine.report(true).row(Check::Licences),
        "sdkmanager --licenses",
    );
}

#[test]
fn no_command_line_tools_is_a_warning() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        let tools = machine.sdk.join("cmdline-tools");
        machine.fake.remove(&tools);
        let report = machine.report(true);
        let row = report.row(Check::CommandLineTools);
        assert_eq!(row.level, Level::Warn, "{os:?}");
        assert!(report.verdict().is_ok(), "{os:?}");
    }
}

#[test]
fn missing_command_line_tools_fail_for_fixes() {
    let mut machine = Machine::healthy(Os::MacOs);
    let sdk = machine.sdk.clone();
    machine
        .fake
        .remove(&sdk.join("cmdline-tools"))
        .remove(&sdk.join("licenses"));
    assert_fails_with(
        machine.report(true).row(Check::CommandLineTools),
        "Install the Android SDK Command-line Tools (Android Studio's SDK Manager, or the \
         command-line tools zip)",
    );
}

#[test]
fn no_device_is_only_a_warning() {
    let mut machine = Machine::healthy(Os::MacOs);
    let adb = machine.adb();
    machine.answer(&adb, &["devices"], 0, "List of devices attached\n\n", "");
    let report = machine.report(true);
    let row = report.row(Check::Device);
    assert_eq!(row.level, Level::Warn);
    assert_eq!(row.fix, None);
    assert!(report.verdict().is_ok());
}

#[test]
fn an_unauthorized_device_fails() {
    let mut machine = Machine::healthy(Os::Linux);
    let adb = machine.adb();
    machine.answer(
        &adb,
        &["devices"],
        0,
        &format!("List of devices attached\n{SERIAL}\tunauthorized\n\n"),
        "",
    );
    let report = machine.report(true);
    assert_fails_with(
        report.row(Check::Device),
        "Allow USB debugging on the device",
    );
    assert!(!report.render().contains(SERIAL));
}

#[test]
fn an_api_29_device_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.attach_device("x86_64", "29");
    let report = machine.report(true);
    let row = report.row(Check::Device);
    assert_fails_with(
        row,
        "Connect a phone with USB debugging on, or start an x86_64 emulator image of API 30 \
         or later",
    );
    assert!(row.found.contains("API 29"), "{row:?}");
    assert!(!report.render().contains(SERIAL));
}

#[test]
fn an_armeabi_device_fails_without_quoting_it() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.attach_device("armeabi-v7a", "34");
    let report = machine.report(true);
    assert_eq!(report.row(Check::Device).level, Level::Fail);
    assert!(!report.render().contains("armeabi"), "{}", report.render());
}

#[test]
fn a_healthy_device_reads_abi_and_api() {
    let report = Machine::healthy(Os::MacOs).report(true);
    assert_eq!(
        report.row(Check::Device).found,
        "1 ready: arm64-v8a, API 36"
    );
}

#[test]
fn no_adb_is_only_a_warning() {
    let mut machine = Machine::healthy(Os::MacOs);
    let adb = machine.adb();
    machine.fake.remove(&adb);
    let report = machine.report(true);
    assert_eq!(report.row(Check::Device).level, Level::Warn);
}

#[test]
fn offline_skips_the_registries() {
    let report = Machine::healthy(Os::MacOs).report(true);
    let row = report.row(Check::Registries);
    assert_eq!(row.level, Level::Warn);
    assert_eq!(row.found, "not checked (--offline)");
    let mut machine = Machine::healthy(Os::MacOs);
    let curl = machine.tool(&machine.tools_bin.clone(), "curl");
    machine.fake.remove(&curl);
    let _ = machine.report(true);
    assert!(
        machine
            .fake
            .invocations()
            .iter()
            .all(|run| !run.program().ends_with("curl")),
        "curl ran offline"
    );
}

#[test]
fn no_curl_reads_not_checked() {
    let mut machine = Machine::healthy(Os::Linux);
    let curl = machine.tool(&machine.tools_bin.clone(), "curl");
    machine.fake.remove(&curl);
    let report = machine.report(false);
    let row = report.row(Check::Registries);
    assert_eq!(row.level, Level::Warn);
    assert_eq!(row.found, "not checked: curl is not on PATH");
}

#[test]
fn an_unreachable_registry_is_a_warning() {
    let mut machine = Machine::healthy(Os::MacOs);
    let curl = machine.tool(&machine.tools_bin.clone(), "curl");
    let url = super::registry_urls()[1].clone();
    machine.answer(
        &curl,
        &["--head", "--fail", "--location", "--max-time", "10", &url],
        28,
        "",
        "",
    );
    let report = machine.report(false);
    let row = report.row(Check::MavenCentral);
    assert_eq!(row.level, Level::Warn);
    assert_eq!(
        row.found,
        "not reachable: Gradle and Cargo need to reach repo1.maven.org; check the proxy \
         settings of both"
    );
    assert_eq!(report.row(Check::CratesIo).level, Level::Ok);
    assert!(report.verdict().is_ok());
}

#[test]
fn outside_an_app_there_is_no_app_row() {
    let report = Machine::healthy(Os::MacOs).report(true);
    for row in &report.rows {
        assert!(
            !matches!(
                row.check,
                Check::AppVersion | Check::AppManifest | Check::AppWrapper
            ),
            "{row:?}"
        );
    }
}

#[test]
fn a_healthy_app_passes_its_rows() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        machine.enter_app();
        let report = machine.report(true);
        assert_eq!(
            report.row(Check::AppVersion).found,
            format!("Framebind {FRAMEWORK_VERSION}")
        );
        for check in [Check::AppVersion, Check::AppManifest, Check::AppWrapper] {
            assert_eq!(
                report.row(check).level,
                Level::Ok,
                "{os:?}: {}",
                report.render()
            );
        }
    }
}

#[test]
fn a_failing_pkgid_fails_with_cargo_fetch() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    let cargo = machine.cargo();
    machine.answer(
        &cargo,
        &["pkgid", "--locked", "--offline", "framebind-android"],
        101,
        "",
        "error: the lock file needs to be updated",
    );
    let report = machine.report(true);
    assert_fails_with(
        report.row(Check::AppVersion),
        "cargo fetch, run in the folder app.rust.workspace names; framebind-android must be a \
         dependency there",
    );
    assert_eq!(
        report.row(Check::AppWrapper).level,
        Level::Ok,
        "the report goes on"
    );
}

#[test]
fn another_framebind_version_fails_with_cargo_install() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    let cargo = machine.cargo();
    machine.answer(
        &cargo,
        &["pkgid", "--locked", "--offline", "framebind-android"],
        0,
        "registry+https://github.com/rust-lang/crates.io-index#framebind-android@0.9.0\n",
        "",
    );
    machine.fake.file(
        &app.join("android").join("build.gradle.kts"),
        b"plugins { id(\"dev.framebind.app\") version \"0.9.0\" apply false }\n",
    );
    let report = machine.report(true);
    let row = report.row(Check::AppVersion);
    assert_fails_with(row, "cargo install framebind-cli --version 0.9.0 --locked");
    assert_eq!(
        row.found,
        format!("this app uses Framebind 0.9.0; this tool is {FRAMEWORK_VERSION}")
    );
}

#[test]
fn split_app_versions_fail_naming_both() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("android").join("build.gradle.kts"),
        b"plugins { id(\"dev.framebind.app\") version \"0.9.0\" apply false }\n",
    );
    let report = machine.report(true);
    let row = report.row(Check::AppVersion);
    assert_eq!(row.level, Level::Fail);
    assert_eq!(
        row.found,
        format!("framebind-android is {FRAMEWORK_VERSION} and the plugin line names 0.9.0")
    );
    assert_eq!(
        row.fix.as_deref(),
        Some(
            format!(
                "Give framebind-android and the plugin line in the build.gradle.kts of \
                 app.android.project one version: {FRAMEWORK_VERSION}, this tool's"
            )
            .as_str()
        )
    );
}

#[test]
fn a_missing_plugin_line_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("android").join("build.gradle.kts"),
        b"plugins { }\n",
    );
    let row = machine.report(true).row(Check::AppVersion).clone();
    assert_eq!(row.level, Level::Fail);
    assert_eq!(
        row.fix.as_deref(),
        Some(
            format!(
                "Add id(\"dev.framebind.app\") version \"{FRAMEWORK_VERSION}\" to the plugins \
                 block of the build.gradle.kts in the folder app.android.project names"
            )
            .as_str()
        )
    );
}

#[test]
fn a_broken_manifest_fails_naming_the_key() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("framebind-app.properties"),
        b"app.android.id = com.example.hello\napp.rust.workspace = .\n",
    );
    let report = machine.report(true);
    let row = report.row(Check::AppManifest);
    assert_fails_with(row, "Edit framebind-app.properties as the line above says");
    assert_eq!(
        row.found,
        "framebind-app.properties has no app.android.project; add it"
    );
    assert_eq!(report.row(Check::AppVersion).level, Level::Warn);
    assert_eq!(report.row(Check::AppWrapper).level, Level::Warn);
}

#[test]
fn the_manifest_row_claims_only_readable_keys() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    let row = machine.report(true).row(Check::AppManifest).clone();
    assert_eq!(
        row.found,
        "app.android.id, app.android.project, app.android.module and app.rust.workspace are \
         readable"
    );
}

#[test]
fn gradlew_without_the_executable_bit_fails() {
    for os in UNIX {
        let mut machine = Machine::healthy(os);
        let app = machine.enter_app();
        machine
            .fake
            .file(&app.join("android").join("gradlew"), b"#!/bin/sh\n");
        assert_fails_with(
            machine.report(true).row(Check::AppWrapper),
            "chmod +x gradlew, run in the folder app.android.project names",
        );
    }
}

#[test]
fn a_missing_gradlew_fails_per_os() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        let app = machine.enter_app();
        machine.fake.remove(&app.join("android").join("gradlew"));
        machine
            .fake
            .remove(&app.join("android").join("gradlew.bat"));
        let report = machine.report(true);
        let row = report.row(Check::AppWrapper);
        assert_eq!(row.level, Level::Fail, "{os:?}");
        assert_eq!(
            row.fix.as_deref(),
            Some(crate::doctor::hints::wrapper_missing(os).as_str())
        );
    }
}

#[test]
fn windows_needs_only_gradlew_bat() {
    let mut machine = Machine::healthy(Os::Windows);
    let app = machine.enter_app();
    machine
        .fake
        .file(&app.join("android").join("gradlew.bat"), b"@echo off\r\n");
    let report = machine.report(true);
    assert_eq!(report.row(Check::AppWrapper).level, Level::Ok);
    assert_eq!(report.row(Check::AppWrapper).found, "gradlew.bat is there");
}

#[test]
fn every_cargo_probe_sets_rustup_auto_install_off() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    let _ = machine.report(false);
    let rust_tools = [machine.cargo(), machine.rustup()];
    let probes: Vec<_> = machine
        .fake
        .invocations()
        .into_iter()
        .filter(|run| rust_tools.iter().any(|tool| run.program() == tool))
        .collect();
    assert_eq!(probes.len(), 5, "{probes:?}");
    for probe in probes {
        assert!(
            probe
                .variables_set()
                .iter()
                .any(|(name, value)| name == "RUSTUP_AUTO_INSTALL" && value == "0"),
            "{probe:?}"
        );
    }
}

#[test]
fn the_java_version_is_read_from_standard_error() {
    let machine = Machine::healthy(Os::MacOs);
    let _ = machine.report(true);
    let java = machine.tool(&machine.tools_bin, "java");
    assert!(
        machine
            .fake
            .recorded()
            .iter()
            .any(|(mode, run)| run.program() == java && *mode == RunMode::Captured)
    );
}

#[test]
fn no_found_path_is_printed() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        machine.enter_app();
        let text = machine.report(false).render();
        for path in [&machine.cargo_bin, &machine.tools_bin, &machine.sdk] {
            assert!(!text.contains(&*path.to_string_lossy()), "{os:?}: {text}");
        }
        assert!(!text.contains("/work"), "{os:?}: {text}");
        assert!(text.is_ascii());
    }
}

#[test]
fn the_report_prints_one_line_per_row() {
    let mut machine = Machine::healthy(Os::MacOs);
    let rustup = machine.rustup();
    machine.fake.remove(&rustup);
    let report = machine.report(true);
    let text = report.render();
    assert!(
        text.starts_with("fail rustup: not found\n     fix: Install Rust"),
        "{text}"
    );
    assert!(text.contains("\nok   cargo: found\n"), "{text}");
    assert!(
        text.contains("\nwarn Rust toolchain: not checked: needs rustup\n"),
        "{text}"
    );
    let fails = report
        .rows
        .iter()
        .filter(|row| row.level == Level::Fail)
        .count();
    assert_eq!(text.lines().count(), report.rows.len() + fails);
}

#[test]
fn a_failing_row_exits_with_setup() {
    let mut machine = Machine::healthy(Os::MacOs);
    let sdk = machine.sdk.clone();
    machine.fake.remove(&sdk.join("licenses"));
    let failure = machine.report(true).verdict().expect_err("a row fails");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.message(),
        Some("1 check of framebind doctor failed; the fix is under it")
    );
    let options = DoctorOptions {
        fix: false,
        offline: true,
    };
    let failure = run(&options, false, &machine.fake).expect_err("a row fails");
    assert_eq!(failure.outcome(), Outcome::Setup);
}

#[test]
fn warnings_alone_exit_zero() {
    let mut machine = Machine::healthy(Os::MacOs);
    let adb = machine.adb();
    machine.answer(&adb, &["devices"], 0, "List of devices attached\n", "");
    let report = machine.report(true);
    assert!(report.rows.iter().any(|row| row.level == Level::Warn));
    assert!(report.verdict().is_ok());
    let options = DoctorOptions {
        fix: false,
        offline: true,
    };
    assert_eq!(run(&options, false, &machine.fake), Ok(()));
}

#[test]
fn every_row_prints_in_the_spec_order() {
    let mut machine = Machine::healthy(Os::MacOs);
    machine.enter_app();
    let order: Vec<Check> = machine
        .report(false)
        .rows
        .iter()
        .map(|row| row.check)
        .collect();
    assert_eq!(
        order,
        [
            Check::Rustup,
            Check::Toolchain,
            Check::Targets,
            Check::Cargo,
            Check::CargoNdk,
            Check::Jdk,
            Check::Sdk,
            Check::CommandLineTools,
            Check::Packages,
            Check::Licences,
            Check::Device,
            Check::Xcode,
            Check::XcodeVersion,
            Check::XcodeTools,
            Check::AppleSdks,
            Check::AppleTargets,
            Check::SigningIdentities,
            Check::SimulatorRuntimes,
            Check::CLibrary,
            Check::CLinker,
            Check::WaylandSession,
            Check::Compositor,
            Check::RuntimeLibraries,
            Check::VulkanDriver,
            Check::Fonts,
            Check::LoaderVariables,
            Check::WindowsVersion,
            Check::MsvcTarget,
            Check::CppBuildTools,
            Check::WindowsSdk,
            Check::Direct3D11,
            Check::VulkanRuntime,
            Check::VulkanDrivers,
            Check::VulkanVariables,
            Check::LongPaths,
            Check::ArchiveTool,
            Check::CratesIo,
            Check::MavenCentral,
            Check::PluginPortal,
            Check::AppVersion,
            Check::AppManifest,
            Check::AppWrapper,
        ]
    );
}

#[test]
fn rustup_channel_names_are_read() {
    for channel in ["stable", "beta", "nightly", "nightly-2026-11-15"] {
        let mut machine = Machine::healthy(Os::MacOs);
        let app = machine.enter_app();
        machine.fake.file(
            &app.join("rust-toolchain.toml"),
            format!("[toolchain]\nchannel = \"{channel}\"\n").as_bytes(),
        );
        let rustup = machine.rustup();
        machine.answer(
            &rustup,
            &["toolchain", "list"],
            0,
            &format!("{channel}-aarch64-apple-darwin (active)\n"),
            "",
        );
        machine.answer(
            &rustup,
            &["target", "list", "--installed", "--toolchain", channel],
            0,
            "aarch64-linux-android\nx86_64-linux-android\n",
            "",
        );
        let report = machine.report(true);
        assert_eq!(
            report.row(Check::Toolchain).found,
            "the channel the app's rust-toolchain.toml names",
            "{}",
            report.render()
        );
        assert_eq!(report.row(Check::Targets).level, Level::Ok, "{channel}");
    }
}

/// `machine` in an app whose `rust-toolchain.toml` holds `line`, with `listed` as
/// `rustup toolchain list`'s output.
fn app_channel(line: &str, listed: &str) -> Machine {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("rust-toolchain.toml"),
        format!("[toolchain]\n{line}\n").as_bytes(),
    );
    let rustup = machine.rustup();
    machine.answer(&rustup, &["toolchain", "list"], 0, listed, "");
    machine
}

#[test]
fn a_custom_channel_is_used_but_not_printed() {
    for channel in ["my-secret-toolchain", "stable-secret-apple-darwin"] {
        let mut machine = app_channel(
            &format!("channel = \"{channel}\""),
            &format!("{channel} (active)\n"),
        );
        let rustup = machine.rustup();
        machine.answer(
            &rustup,
            &["target", "list", "--installed", "--toolchain", channel],
            0,
            "aarch64-linux-android\n",
            "",
        );
        let report = machine.report(true);
        assert_eq!(report.row(Check::Toolchain).level, Level::Ok, "{channel}");
        assert_fails_with(
            report.row(Check::Targets),
            "rustup target add --toolchain <that toolchain> x86_64-linux-android, with the \
             toolchain the app's rust-toolchain.toml names",
        );
        assert!(!report.render().contains("secret"), "{}", report.render());
    }
}

#[test]
fn a_single_quoted_channel_is_read() {
    let machine = app_channel("channel = '1.101.0'", "1.101.0-aarch64-apple-darwin\n");
    let report = machine.report(true);
    assert_eq!(
        report.row(Check::Toolchain).level,
        Level::Ok,
        "{}",
        report.render()
    );
}

#[test]
fn nightly_does_not_match_a_dated_nightly() {
    let machine = app_channel(
        "channel = \"nightly\"",
        "nightly-2026-11-15-aarch64-apple-darwin\n",
    );
    assert_eq!(
        machine.report(true).row(Check::Toolchain).level,
        Level::Fail
    );
}

#[test]
fn cargo_ndk_runs_on_the_checked_toolchain() {
    let machine = Machine::healthy(Os::Linux);
    let _ = machine.report(true);
    let cargo = machine.cargo();
    let probe = machine
        .fake
        .invocations()
        .into_iter()
        .find(|run| run.program() == cargo && run.arguments()[0] == "ndk")
        .expect("cargo ndk ran");
    assert!(
        probe
            .variables_set()
            .iter()
            .any(|(name, value)| name == "RUSTUP_TOOLCHAIN" && value == "1.101.0"),
        "{probe:?}"
    );
}

/// A project somebody else wrote can hold a cargo alias named `ndk`, a compiler in its cargo
/// settings and a toolchain file that names a folder of programs. cargo and rustup read them from the
/// folder they run in, so nothing runs there but `cargo pkgid`, which is given its toolchain by name.
#[test]
fn no_file_of_the_app_decides_what_runs() {
    for os in Os::ALL {
        let mut machine = Machine::healthy(os);
        let app = machine.enter_app();
        let _ = machine.report(false);
        let mut in_the_app = Vec::new();
        for run in machine.fake.invocations() {
            if run.folder().starts_with("/work") {
                in_the_app.push(run);
            } else {
                assert_eq!(
                    Some(run.folder()),
                    run.program().parent(),
                    "{os:?}: {run:?}"
                );
            }
        }
        let [pkgid] = in_the_app.as_slice() else {
            panic!("{os:?}: {in_the_app:?}");
        };
        assert_eq!(pkgid.arguments()[0], "pkgid", "{os:?}");
        assert_eq!(pkgid.folder(), app.join("."), "{os:?}");
        assert!(
            pkgid
                .variables_set()
                .contains(&("RUSTUP_TOOLCHAIN".to_owned(), "1.101.0".into())),
            "{os:?}: {pkgid:?}"
        );
    }
}

/// `sdk.dir` is a line of the app's folder: its adb is not run, one of the developer's own is.
#[test]
fn an_adb_only_the_app_names_is_not_run() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    let own = machine.adb();
    let theirs = app.join("sdk").join("platform-tools").join("adb");
    machine.fake.executable(&theirs).file(
        &app.join("android").join("local.properties"),
        b"sdk.dir=/work/hello/sdk\n",
    );
    let report = machine.report(true);
    assert_eq!(report.row(Check::Device).level, Level::Ok);
    machine.fake.remove(&own);
    let report = machine.report(true);
    let row = report.row(Check::Device);
    assert_eq!(row.level, Level::Warn);
    assert!(
        row.found
            .starts_with("not checked: only sdk.dir in local.properties names an adb"),
        "{row:?}"
    );
    let ran = machine.fake.invocations();
    assert!(ran.iter().any(|run| run.program() == own));
    assert!(ran.iter().all(|run| run.program() != theirs));
}

#[test]
fn a_missing_app_folder_fails_the_manifest_row() {
    for (key, folder) in [
        ("app.rust.workspace", "."),
        ("app.android.project", "android"),
    ] {
        let mut machine = Machine::healthy(Os::MacOs);
        let app = machine.enter_app();
        let manifest = format!(
            "app.android.id = com.example.hello\napp.android.project = {}\n\
             app.rust.workspace = {}\n",
            if folder == "android" {
                "gone"
            } else {
                "android"
            },
            if folder == "." { "gone" } else { "." },
        );
        machine
            .fake
            .file(&app.join("framebind-app.properties"), manifest.as_bytes());
        let report = machine.report(true);
        let row = report.row(Check::AppManifest);
        assert_fails_with(row, "Edit framebind-app.properties as the line above says");
        assert_eq!(
            row.found,
            format!("the folder {key} names in framebind-app.properties does not exist")
        );
        assert_eq!(report.row(Check::Rustup).level, Level::Ok, "{key}");
        assert_eq!(report.row(Check::AppVersion).level, Level::Warn, "{key}");
        assert!(
            machine
                .fake
                .invocations()
                .iter()
                .all(|run| !run.folder().ends_with("gone")),
            "{key}"
        );
    }
}

#[test]
fn a_failing_probe_is_its_own_row() {
    let machine = Machine::healthy(Os::MacOs);
    let cases: [(std::path::PathBuf, &[&str], Check, Level); 6] = [
        (machine.rustup(), &["--version"], Check::Rustup, Level::Fail),
        (
            machine.rustup(),
            &["toolchain", "list"],
            Check::Toolchain,
            Level::Warn,
        ),
        (
            machine.rustup(),
            &["target", "list", "--installed", "--toolchain", "1.101.0"],
            Check::Targets,
            Level::Warn,
        ),
        (
            machine.cargo(),
            &["ndk", "--version"],
            Check::CargoNdk,
            Level::Fail,
        ),
        (
            machine.tool(&machine.tools_bin, "java"),
            &["-version"],
            Check::Jdk,
            Level::Fail,
        ),
        (machine.adb(), &["devices"], Check::Device, Level::Warn),
    ];
    for (program, arguments, check, level) in cases {
        let mut machine = Machine::healthy(Os::MacOs);
        machine.answer(&program, arguments, 1, "", "error");
        let report = machine.report(true);
        let row = report.row(check);
        assert_eq!(row.level, level, "{check:?}: {}", report.render());
        let fix = match check {
            Check::Rustup => Some(crate::doctor::hints::rustup(Os::MacOs)),
            Check::CargoNdk => Some(crate::doctor::hints::cargo_ndk()),
            Check::Jdk => Some(crate::doctor::hints::jdk(Os::MacOs)),
            _ => None,
        };
        assert_eq!(row.fix, fix, "{check:?}");
    }
}

#[test]
fn cargo_ndk_without_a_version_fails() {
    let mut machine = Machine::healthy(Os::MacOs);
    let cargo = machine.cargo();
    machine.answer(&cargo, &["ndk", "--version"], 0, "cargo-ndk\n", "");
    let report = machine.report(true);
    let row = report.row(Check::CargoNdk);
    assert_fails_with(row, "cargo install cargo-ndk --version 4.1.2 --locked");
    assert_eq!(
        row.found,
        "cargo ndk --version printed no version this tool reads"
    );
}

#[test]
fn java_without_a_version_fails() {
    let mut machine = Machine::healthy(Os::Windows);
    let java = machine.tool(&machine.tools_bin.clone(), "java");
    machine.answer(&java, &["-version"], 0, "", "Picked up JAVA_TOOL_OPTIONS\n");
    let report = machine.report(true);
    let row = report.row(Check::Jdk);
    assert_fails_with(row, &crate::doctor::hints::jdk(Os::Windows));
    assert_eq!(
        row.found,
        "java -version printed no version this tool reads"
    );
}

#[test]
fn a_registry_without_the_version_says_so() {
    let mut machine = Machine::healthy(Os::MacOs);
    let curl = machine.tool(&machine.tools_bin.clone(), "curl");
    let url = super::registry_urls()[0].clone();
    machine.answer(
        &curl,
        &["--head", "--fail", "--location", "--max-time", "10", &url],
        22,
        "",
        "",
    );
    let report = machine.report(false);
    let row = report.row(Check::CratesIo);
    assert_eq!(row.level, Level::Warn);
    assert_eq!(
        row.found,
        format!("index.crates.io answered, but has no Framebind {FRAMEWORK_VERSION}")
    );
}

#[test]
fn the_tools_row_names_which_sdkmanager() {
    let report = Machine::healthy(Os::Linux).report(true);
    assert_eq!(
        report.row(Check::CommandLineTools).found,
        "sdkmanager is in the SDK's cmdline-tools/latest/bin; each sdkmanager line below means \
         that one"
    );
}

#[test]
fn an_offline_device_is_only_a_warning() {
    let mut machine = Machine::healthy(Os::MacOs);
    let adb = machine.adb();
    machine.answer(
        &adb,
        &["devices"],
        0,
        "List of devices attached\nx\toffline\n",
        "",
    );
    let row = machine.report(true).row(Check::Device).clone();
    assert_eq!(row.level, Level::Warn);
    assert_eq!(
        row.found,
        "1 offline or without permission; only framebind run needs one"
    );
}

#[test]
fn a_failed_getprop_fails_the_device() {
    let mut machine = Machine::healthy(Os::MacOs);
    let adb = machine.adb();
    machine.answer(
        &adb,
        &["-s", SERIAL, "shell", "getprop", "ro.build.version.sdk"],
        1,
        "",
        "",
    );
    let row = machine.report(true).row(Check::Device).clone();
    assert_eq!(row.level, Level::Fail);
    assert_eq!(row.found, "arm64-v8a, an API level adb did not report");
}

#[test]
fn a_missing_sdk_dir_folder_names_sdk_dir() {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    machine.fake.file(
        &app.join("android").join("local.properties"),
        b"sdk.dir=/nowhere\n",
    );
    let report = machine.report(true);
    let row = report.row(Check::Sdk);
    assert_eq!(
        row.found,
        "the folder sdk.dir in local.properties names does not exist"
    );
    assert_eq!(row.fix.as_deref(), Some(crate::doctor::hints::sdk_dir()));
}

#[test]
fn several_failing_rows_name_their_count() {
    let mut machine = Machine::healthy(Os::MacOs);
    let sdk = machine.sdk.clone();
    let java = machine.tool(&machine.tools_bin.clone(), "java");
    machine.fake.remove(&sdk.join("licenses")).remove(&java);
    let failure = machine.report(true).verdict().expect_err("rows fail");
    assert_eq!(
        failure.message(),
        Some("2 checks of framebind doctor failed; each fix is under its check")
    );
}

/// `machine`'s app with the plugin applied without a version, as the framework's own apps do,
/// and `settings` as its Gradle root's settings file; the build at `../../plugin-src` (from the
/// root) declares the plugin.
fn app_with_settings(settings: &str) -> Machine {
    let mut machine = Machine::healthy(Os::MacOs);
    let app = machine.enter_app();
    let root = app.join("android");
    machine
        .fake
        .file(
            &root.join("build.gradle.kts"),
            b"plugins {\n    id(\"dev.framebind.app\") apply false\n}\n",
        )
        .file(&root.join("settings.gradle.kts"), settings.as_bytes())
        .file(
            &root.join("../../plugin-src").join("build.gradle.kts"),
            b"gradlePlugin { plugins { register(\"app\") {\n id = \"dev.framebind.app\"\n } } }\n",
        );
    machine
}

const INCLUDING_SETTINGS: &str = "pluginManagement {\n    includeBuild(\"../../plugin-src\")\n}\n";

#[test]
fn an_included_plugin_build_passes_the_version_row() {
    let report = app_with_settings(INCLUDING_SETTINGS).report(true);
    let row = report.row(Check::AppVersion);
    assert_eq!(row.level, Level::Ok, "{}", report.render());
    assert_eq!(
        row.found,
        "the plugin comes from an included build, so its version is that tree's"
    );
    assert!(
        !report.render().contains("plugin-src"),
        "{}",
        report.render()
    );
}

#[test]
fn an_included_plugin_still_compares_the_crate() {
    let mut machine = app_with_settings(INCLUDING_SETTINGS);
    let cargo = machine.cargo();
    machine.answer(
        &cargo,
        &["pkgid", "--locked", "--offline", "framebind-android"],
        0,
        "path+file:///work/framebind/crates/framebind-android#0.9.0\n",
        "",
    );
    assert_fails_with(
        machine.report(true).row(Check::AppVersion),
        "cargo install framebind-cli --version 0.9.0 --locked",
    );
}

#[test]
fn no_include_and_no_version_still_fails() {
    let report =
        app_with_settings("pluginManagement {\n    repositories { google() }\n}\n").report(true);
    assert_fails_with(
        report.row(Check::AppVersion),
        &crate::doctor::hints::plugin_line(),
    );
}

#[test]
fn an_unrelated_included_build_still_fails() {
    let report =
        app_with_settings("pluginManagement {\n    includeBuild(\"../tools\")\n}\n").report(true);
    assert_eq!(report.row(Check::AppVersion).level, Level::Fail);
}
