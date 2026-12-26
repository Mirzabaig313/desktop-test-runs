//! The Linux rows of `doctor`: each answer that warns or fails with its fix line, on a healthy
//! Linux machine with one part changed, and the machines and apps where no row applies.

use std::path::{Path, PathBuf};

use super::{Machine, assert_fails_with};
use crate::arguments::DoctorOptions;
use crate::doctor::{Check, Level, Row, doctor};
use crate::system::Os;

const LINUX_CHECKS: [Check; 8] = [
    Check::CLibrary,
    Check::CLinker,
    Check::WaylandSession,
    Check::Compositor,
    Check::RuntimeLibraries,
    Check::VulkanDriver,
    Check::Fonts,
    Check::LoaderVariables,
];

const DRIVERS: &str = "/usr/share/vulkan/icd.d";

const VULKAN_FIX: &str = "Install your GPU's Vulkan driver (Mesa: mesa-vulkan-drivers)";

const WAYLAND_FIX: &str =
    "Log in to a Wayland session (GNOME and KDE offer one at the login screen)";

fn linux() -> Machine {
    Machine::healthy(Os::Linux)
}

fn row(machine: &Machine, check: Check) -> Row {
    machine.report(true).row(check).clone()
}

/// Asserts `row` warns with `found`, and with `fix` under it when there is one.
fn assert_warns(row: &Row, found: &str, fix: Option<&str>) {
    assert_eq!(row.level, Level::Warn, "{row:?}");
    assert_eq!(row.found, found);
    assert_eq!(row.fix.as_deref(), fix, "{row:?}");
}

fn ran(machine: &Machine, name: &str) -> bool {
    machine
        .fake
        .invocations()
        .iter()
        .any(|run| run.program().file_name().is_some_and(|file| file == name))
}

/// The answer of `rustc -vV` for a toolchain of `host`.
fn rustc_of(machine: &mut Machine, host: &str) {
    let rustc = machine.rustc();
    let output = format!("rustc 1.101.0 (stub)\nbinary: rustc\nhost: {host}\nrelease: 1.101.0\n");
    machine.answer(&rustc, &["-vV"], 0, &output, "");
}

/// `ldconfig -p` with one 64-bit line for each of `names`.
fn libraries(machine: &mut Machine, names: &[&str]) {
    let lines: String = names
        .iter()
        .map(|name| format!("\t{name} (libc6,x86-64) => /lib/x86_64-linux-gnu/{name}\n"))
        .collect();
    let output = format!(
        "{} libs found in cache `/etc/ld.so.cache'\n{lines}",
        names.len()
    );
    machine.answer(Path::new("/sbin/ldconfig"), &["-p"], 0, &output, "");
}

/// Leaves only the driver files `names` on the machine.
fn drivers(machine: &mut Machine, names: &[&str]) {
    machine.fake.remove(Path::new(DRIVERS));
    for name in names {
        machine.fake.file(&Path::new(DRIVERS).join(name), b"{}");
    }
}

#[test]
fn a_healthy_linux_machine_names_what_it_found() {
    let text = linux().report(true).render();
    for line in [
        "ok   C library: glibc, x86_64\n",
        "ok   C linker: cc found\n",
        "ok   Wayland session: found\n",
        "ok   compositor: GNOME\n",
        "ok   runtime libraries: libwayland-client.so.0, libxkbcommon.so.0, libfontconfig.so.1 \
         and libvulkan.so.1\n",
        "ok   Vulkan driver: 2 driver files\n",
        "ok   fonts: 3 fonts\n",
        "ok   loader variables: none set\n",
    ] {
        assert!(text.contains(line), "{line}in {text}");
    }
}

#[test]
fn every_linux_row_is_na_off_linux() {
    for os in [Os::MacOs, Os::Windows] {
        let machine = Machine::healthy(os);
        for check in LINUX_CHECKS {
            let row = row(&machine, check);
            assert_eq!(row.level, Level::NotApplicable, "{os:?} {check:?}");
            assert_eq!(row.found, "not applicable on this OS", "{os:?} {check:?}");
            assert_eq!(row.fix, None);
        }
        for tool in ["rustc", "ldconfig", "fc-list"] {
            assert!(!ran(&machine, tool), "{os:?}: {tool} ran");
        }
    }
}

#[test]
fn every_linux_row_is_na_without_linux() {
    let mut machine = linux();
    machine.enter_app();
    machine.add_desktop_file("windows");
    // Each of these would warn or fail in an app with Linux.
    machine.fake.remove(&PathBuf::from("/usr/bin/cc"));
    machine.fake.variable("WAYLAND_DISPLAY", "");
    machine.fake.variable("LD_PRELOAD", "/tmp/a.so");
    for check in LINUX_CHECKS {
        let row = row(&machine, check);
        assert_eq!(row.level, Level::NotApplicable, "{check:?}");
        assert_eq!(
            row.found, "not applicable: the app's platforms do not include linux",
            "{check:?}"
        );
    }
    for tool in ["rustc", "ldconfig", "fc-list"] {
        assert!(!ran(&machine, tool), "{tool} ran");
    }
}

#[test]
fn an_app_with_linux_has_its_rows() {
    let mut machine = linux();
    machine.enter_app();
    machine.add_desktop_file("linux");
    for check in LINUX_CHECKS {
        assert_eq!(row(&machine, check).level, Level::Ok, "{check:?}");
    }
    assert_eq!(row(&machine, Check::DesktopSettings).level, Level::Ok);
}

#[test]
fn a_malformed_desktop_file_fails_its_own_row() {
    let mut machine = linux();
    machine.enter_app();
    machine.add_desktop_file("linux,mac");
    let row = row(&machine, Check::DesktopSettings);
    assert_fails_with(
        &row,
        "Edit framebind-desktop.properties as the line above says",
    );
    assert_eq!(
        row.found,
        "desktop.platforms in framebind-desktop.properties is not linux, windows or linux,windows"
    );
    // The Linux rows still run, since the file says a desktop half is there.
    assert_eq!(self::row(&machine, Check::CLinker).level, Level::Ok);
}

#[test]
fn an_app_with_no_desktop_file_has_no_row() {
    let mut machine = linux();
    machine.enter_app();
    let report = machine.report(true);
    assert!(
        report
            .rows
            .iter()
            .all(|row| row.check != Check::DesktopSettings)
    );
}

#[test]
fn a_desktop_only_app_skips_the_android_rows() {
    let mut machine = linux();
    machine.fake.current_folder("/work/hello");
    machine.add_desktop_file("linux");
    let report = machine.report(true);
    for check in [Check::Jdk, Check::Sdk, Check::CargoNdk, Check::AppManifest] {
        assert_eq!(report.row(check).level, Level::NotApplicable, "{check:?}");
    }
    assert_eq!(report.row(Check::CLinker).level, Level::Ok);
    assert!(report.verdict().is_ok(), "{}", report.render());
}

const HOST_FIX: &str = "Use a rustup toolchain whose host is x86_64-unknown-linux-gnu or \
                        aarch64-unknown-linux-gnu";

#[test]
fn another_c_library_fails() {
    for host in ["x86_64-unknown-linux-musl", "x86_64-unknown-linux-ohos"] {
        let mut machine = linux();
        rustc_of(&mut machine, host);
        let row = row(&machine, Check::CLibrary);
        assert_fails_with(&row, HOST_FIX);
        assert_eq!(
            row.found,
            "the Rust toolchain is not one for glibc, the C library this version builds Linux \
             apps for"
        );
    }
}

#[test]
fn another_processor_fails() {
    let mut machine = linux();
    rustc_of(&mut machine, "riscv64gc-unknown-linux-gnu");
    let row = row(&machine, Check::CLibrary);
    assert_fails_with(&row, HOST_FIX);
    assert_eq!(
        row.found,
        "the Rust toolchain is for a processor this version builds no Linux app for"
    );
    let mut machine = linux();
    rustc_of(&mut machine, "aarch64-unknown-linux-gnu");
    assert_eq!(self::row(&machine, Check::CLibrary).found, "glibc, aarch64");
}

#[test]
fn an_unread_host_warns() {
    let mut machine = linux();
    let rustc = machine.rustc();
    machine.answer(&rustc, &["-vV"], 1, "", "no toolchain\n");
    let failed = "not checked: rustc -vV named no host";
    assert_warns(&row(&machine, Check::CLibrary), failed, None);
    machine.fake.remove(&rustc);
    let missing = "not checked: rustc not found";
    assert_warns(&row(&machine, Check::CLibrary), missing, None);
}

#[test]
fn no_toolchain_leaves_the_library_unchecked() {
    let mut machine = linux();
    let rustup = machine.rustup();
    machine.answer(&rustup, &["toolchain", "list"], 0, "stable-x\n", "");
    assert_warns(
        &row(&machine, Check::CLibrary),
        "not checked: needs the Rust toolchain",
        None,
    );
    assert!(!ran(&machine, "rustc"));
}

#[test]
fn a_missing_cc_fails() {
    let mut machine = linux();
    machine.fake.remove(&PathBuf::from("/usr/bin/cc"));
    let row = row(&machine, Check::CLinker);
    assert_eq!(row.found, "cc not found");
    assert_fails_with(
        &row,
        "Install a C compiler: sudo apt install gcc, or sudo dnf install gcc, or sudo pacman -S \
         gcc",
    );
}

#[test]
fn an_x11_session_names_x11() {
    let mut machine = linux();
    machine.fake.variable("WAYLAND_DISPLAY", "");
    machine.fake.variable("DISPLAY", ":0");
    assert_warns(
        &row(&machine, Check::WaylandSession),
        "this is an X11 session, and this version's apps run on Wayland only",
        Some(WAYLAND_FIX),
    );
}

#[test]
fn no_session_warns() {
    let mut machine = linux();
    machine.fake.variable("WAYLAND_DISPLAY", "");
    let found = "no Wayland session here; an app exits with code 4 without one";
    let row = row(&machine, Check::WaylandSession);
    assert_warns(&row, found, Some(WAYLAND_FIX));
    assert!(machine.report(true).verdict().is_ok(), "a build needs none");
}

#[test]
fn a_missing_socket_warns() {
    let found = "WAYLAND_DISPLAY names no socket that exists";
    for (display, folder) in [
        ("wayland-9", "/run/user/1000"),
        ("wayland-0", ""),
        ("wayland-0", "run/user/1000"),
        ("/run/elsewhere/wayland-0", "/run/user/1000"),
    ] {
        let mut machine = linux();
        machine.fake.variable("WAYLAND_DISPLAY", display);
        machine.fake.variable("XDG_RUNTIME_DIR", folder);
        assert_warns(
            &row(&machine, Check::WaylandSession),
            found,
            Some(WAYLAND_FIX),
        );
    }
}

#[test]
fn an_absolute_display_needs_no_runtime_folder() {
    let mut machine = linux();
    machine
        .fake
        .variable("WAYLAND_DISPLAY", "/run/user/1000/wayland-0")
        .variable("XDG_RUNTIME_DIR", "");
    assert_eq!(row(&machine, Check::WaylandSession).level, Level::Ok);
}

#[test]
fn the_compositor_value_is_never_printed() {
    for (value, found) in [
        ("KDE", "KDE"),
        ("ubuntu:GNOME", "GNOME"),
        ("Sway", "sway"),
        ("Hyprland", "Hyprland"),
        ("weston", "weston"),
        ("secret", "other"),
        ("GNOME-secret", "other"),
        ("", "other"),
    ] {
        let mut machine = linux();
        machine.fake.variable("XDG_CURRENT_DESKTOP", value);
        let report = machine.report(true);
        let row = report.row(Check::Compositor);
        assert_eq!((row.level, row.found.as_str()), (Level::Ok, found));
        assert!(!report.render().contains("secret"));
    }
}

#[test]
fn a_missing_library_is_named() {
    for (missing, package) in [
        ("libwayland-client.so.0", "libwayland-client0"),
        ("libxkbcommon.so.0", "libxkbcommon0"),
        ("libfontconfig.so.1", "libfontconfig1"),
        ("libvulkan.so.1", "libvulkan1"),
    ] {
        let mut machine = linux();
        let left: Vec<&str> = super::LINUX_SONAMES
            .into_iter()
            .filter(|name| *name != missing)
            .collect();
        libraries(&mut machine, &left);
        let found = format!("missing: {missing}; an app needs each of them to start");
        let fix = format!("sudo apt install {package} (the names of Debian and Ubuntu)");
        assert_warns(&row(&machine, Check::RuntimeLibraries), &found, Some(&fix));
    }
}

#[test]
fn only_a_64_bit_library_of_that_name_counts() {
    let mut machine = linux();
    let output = "4 libs found in cache `/etc/ld.so.cache'\n\
                  \tlibwayland-client.so.0 (libc6) => /lib/i386-linux-gnu/libwayland-client.so.0\n\
                  \tlibxkbcommon.so.0.1 (libc6,x86-64) => /lib/libxkbcommon.so.0.1\n\
                  \tlibfontconfig.so.1 (libc6,AArch64) => /lib/libfontconfig.so.1\n\
                  \tlibvulkan.so.1 (libc6,x86-64) => /lib/libvulkan.so.1\n";
    machine.answer(Path::new("/sbin/ldconfig"), &["-p"], 0, output, "");
    assert_warns(
        &row(&machine, Check::RuntimeLibraries),
        "missing: libwayland-client.so.0 and libxkbcommon.so.0; an app needs each of them to start",
        Some("sudo apt install libwayland-client0 libxkbcommon0 (the names of Debian and Ubuntu)"),
    );
}

#[test]
fn an_unread_library_list_warns() {
    let mut machine = linux();
    machine.answer(Path::new("/sbin/ldconfig"), &["-p"], 1, "", "");
    let failed = "not checked: ldconfig -p failed";
    assert_warns(&row(&machine, Check::RuntimeLibraries), failed, None);
    machine.fake.remove(Path::new("/sbin/ldconfig"));
    // One on `PATH` is not looked at.
    machine.fake.executable(Path::new("/usr/bin/ldconfig"));
    let missing = "not checked: no ldconfig in /sbin or /usr/sbin";
    assert_warns(&row(&machine, Check::RuntimeLibraries), missing, None);
}

#[test]
fn no_icd_warns() {
    let mut machine = linux();
    drivers(&mut machine, &["README"]);
    assert_warns(
        &row(&machine, Check::VulkanDriver),
        "no driver file; an app exits with code 3 when no Vulkan device draws",
        Some(VULKAN_FIX),
    );
}

#[test]
fn lavapipe_alone_warns() {
    let mut machine = linux();
    drivers(&mut machine, &["lvp_icd.x86_64.json", "lvp_icd.json"]);
    assert_warns(
        &row(&machine, Check::VulkanDriver),
        "Mesa's lavapipe only, which draws on the processor",
        Some(VULKAN_FIX),
    );
}

/// Mesa's package installs the files of all its drivers, on a machine with no graphics card too.
#[test]
fn no_render_node_warns() {
    for (names, found) in [
        (
            &["intel_icd.json", "lvp_icd.json"][..],
            "2 driver files and no graphics device (no render node in /dev/dri); an app draws on \
             the processor",
        ),
        (
            &["lvp_icd.json"],
            "1 driver file and no graphics device (no render node in /dev/dri); an app draws on \
             the processor",
        ),
        (
            &["intel_icd.json"],
            "1 driver file and no graphics device (no render node in /dev/dri); an app exits with \
             code 3 when no Vulkan device draws",
        ),
    ] {
        let mut machine = linux();
        drivers(&mut machine, names);
        machine.fake.remove(Path::new("/dev/dri/renderD128"));
        // A card node alone is a display, which draws nothing.
        machine.fake.file(Path::new("/dev/dri/card0"), b"");
        assert_warns(&row(&machine, Check::VulkanDriver), found, None);
        machine.fake.remove(Path::new("/dev/dri"));
        assert_warns(&row(&machine, Check::VulkanDriver), found, None);
        assert!(machine.report(true).verdict().is_ok(), "a build needs none");
    }
}

#[test]
fn each_driver_folder_is_counted() {
    for folder in [
        "/etc/vulkan/icd.d",
        "/usr/local/share/vulkan/icd.d",
        "/run/opengl-driver/share/vulkan/icd.d",
    ] {
        let mut machine = linux();
        drivers(&mut machine, &["lvp_icd.json"]);
        machine
            .fake
            .file(&Path::new(folder).join("nvidia_icd.json"), b"{}");
        let row = row(&machine, Check::VulkanDriver);
        assert_eq!(row.level, Level::Ok, "{folder}");
        assert_eq!(row.found, "1 driver file", "{folder}");
    }
}

#[test]
fn no_font_warns() {
    let mut machine = linux();
    let list = Path::new("/usr/bin/fc-list");
    machine.answer(list, &[], 0, "", "");
    assert_warns(
        &row(&machine, Check::Fonts),
        "none; an app exits with code 2 without one",
        Some("Install fonts: sudo apt install fonts-noto-core"),
    );
    machine.answer(list, &[], 1, "", "");
    let failed = "not checked: fc-list failed";
    assert_warns(&row(&machine, Check::Fonts), failed, None);
    machine.fake.remove(list);
    let missing = "not checked: fc-list not found";
    assert_warns(&row(&machine, Check::Fonts), missing, None);
}

#[test]
fn each_loader_variable_prints_its_name_only() {
    for name in [
        "LD_LIBRARY_PATH",
        "LD_PRELOAD",
        "VK_ICD_FILENAMES",
        "VK_DRIVER_FILES",
        "VK_ADD_DRIVER_FILES",
        "VK_LAYER_PATH",
        "VK_INSTANCE_LAYERS",
    ] {
        let mut machine = linux();
        machine.fake.variable(name, "/home/me/secret");
        let report = machine.report(true);
        assert_warns(
            report.row(Check::LoaderVariables),
            &format!(
                "{name} is set: libraries, Vulkan drivers or Vulkan layers may load from a place \
                 it names"
            ),
            None,
        );
        assert!(!report.render().contains("secret"), "{name}");
    }
    let mut machine = linux();
    machine
        .fake
        .variable("LD_PRELOAD", "/a")
        .variable("VK_LAYER_PATH", "/b");
    assert_warns(
        &row(&machine, Check::LoaderVariables),
        "LD_PRELOAD and VK_LAYER_PATH are set: libraries, Vulkan drivers or Vulkan layers may \
         load from a place they name",
        None,
    );
}

#[test]
fn fix_offers_nothing_for_linux_rows() {
    let mut machine = linux();
    rustc_of(&mut machine, "x86_64-unknown-linux-musl");
    libraries(&mut machine, &[]);
    drivers(&mut machine, &[]);
    machine.answer(Path::new("/usr/bin/fc-list"), &[], 0, "", "");
    machine.fake.remove(Path::new("/usr/bin/cc"));
    machine.fake.variable("WAYLAND_DISPLAY", "");
    machine.fake.input("y");
    let mut printed = String::new();
    let options = DoctorOptions {
        fix: true,
        offline: true,
    };
    let result = doctor(&options, false, &machine.fake, &mut |text| {
        printed.push_str(text);
        Ok(())
    });
    assert!(result.is_err(), "two rows fail");
    assert!(
        printed.contains("nothing doctor --fix can install"),
        "{printed}"
    );
    // Only the probes ran: no package manager and no `sudo`.
    for tool in ["sudo", "apt", "apt-get", "dnf", "pacman"] {
        assert!(!ran(&machine, tool), "{tool} ran");
    }
}
