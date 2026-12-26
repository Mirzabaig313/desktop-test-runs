//! The Linux rows of `framebind doctor`: what a build needs (the C library the toolchain is for, a
//! C compiler to link with) and what running the app needs (a Wayland session, the libraries the
//! host loads as it starts, a Vulkan driver, a font). On any other OS each row is "not applicable
//! on this OS" and no tool runs.
//!
//! A row fails only for what a build needs; what only a run needs is a warning, so a build machine
//! with no display or GPU passes. The rows read variables, files and three tools (`rustc -vV`,
//! `ldconfig -p`, `fc-list`); none connects to a display or loads a library. A variable's value, a
//! path, a font's name and a line of a tool are never printed: a row prints fixed sentences,
//! counts, names from the lists below and the names of the variables it found set. `--fix`
//! installs nothing for these rows: a system package needs the administrator and changes the
//! whole machine, so each fix is a line the developer runs.

use std::path::{Path, PathBuf};

use super::checks::{Host, Machine, names_list};
use super::{Check, Row, hints};
use crate::pins::LINUX_TARGETS;
use crate::system::Os;
use crate::tools;

/// The eight checks, in the report's order.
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

/// The compositors the row names; any other value of `XDG_CURRENT_DESKTOP` reads "other".
const COMPOSITORS: [&str; 5] = ["GNOME", "KDE", "sway", "weston", "Hyprland"];

/// The libraries the Linux host loads as an app starts, each with the package Debian and Ubuntu
/// have it in: the Wayland client, the keymaps, the fonts' list and the Vulkan loader.
const RUNTIME_LIBRARIES: [(&str, &str); 4] = [
    ("libwayland-client.so.0", "libwayland-client0"),
    ("libxkbcommon.so.0", "libxkbcommon0"),
    ("libfontconfig.so.1", "libfontconfig1"),
    ("libvulkan.so.1", "libvulkan1"),
];

/// What `ldconfig -p` writes in the flags of a library for the 64-bit processors apps are built
/// for. A 32-bit library of the same name has neither.
const LIBRARY_PROCESSORS: [&str; 2] = ["x86-64", "AArch64"];

/// The folders the Vulkan loader reads its drivers' manifests from, those of a user left out. The
/// last is NixOS's: nixpkgs builds the loader with `SYSCONFDIR` as `/run/opengl-driver/share`
/// (`driverLink` in its `add-driver-runpath.nix`), to which the loader adds `vulkan/icd.d`.
const DRIVER_FOLDERS: [&str; 4] = [
    "/usr/share/vulkan/icd.d",
    "/etc/vulkan/icd.d",
    "/usr/local/share/vulkan/icd.d",
    "/run/opengl-driver/share/vulkan/icd.d",
];

/// Where the kernel puts a node for each graphics device, and how the name of one that can draw
/// starts (`renderD128`); a `card` node may be a display alone. That every graphics driver makes a
/// render node is not checked, so the row only warns.
const DEVICE_FOLDER: &str = "/dev/dri";
const RENDER_NODE: &str = "renderD";

/// How the manifests of Mesa's lavapipe start, the Vulkan driver that draws on the processor.
const LAVAPIPE: &str = "lvp_icd";

/// The variables that make the dynamic loader or the Vulkan loader look elsewhere.
const LOADER_VARIABLES: [&str; 7] = [
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "VK_ICD_FILENAMES",
    "VK_DRIVER_FILES",
    "VK_ADD_DRIVER_FILES",
    "VK_LAYER_PATH",
    "VK_INSTANCE_LAYERS",
];

/// The eight rows, in the report's order. `host` asks `rustc` for the triple the toolchain checked
/// is for, and runs only where the rows apply.
pub(super) fn rows(machine: &Machine<'_>, host: impl FnOnce() -> Host) -> Vec<Row> {
    if machine.os != Os::Linux {
        return LINUX_CHECKS.map(Row::not_applicable).into();
    }
    if !machine.linux() {
        return LINUX_CHECKS
            .map(|check| Row::not_in_platforms(check, "linux"))
            .into();
    }
    vec![
        c_library_row(&host()),
        c_linker_row(machine),
        session_row(machine),
        compositor_row(machine),
        libraries_row(machine),
        driver_row(machine),
        fonts_row(machine),
        loader_row(machine),
    ]
}

/// The toolchain's own triple is the one an app is built for, and it must be one of
/// [`LINUX_TARGETS`].
fn c_library_row(host: &Host) -> Row {
    let host = match host {
        Ok(host) => host.as_str(),
        Err(why) => return Row::warn(Check::CLibrary, *why),
    };
    if LINUX_TARGETS.contains(&host) {
        let processor = host.split('-').next().unwrap_or_default();
        return Row::ok(Check::CLibrary, format!("glibc, {processor}"));
    }
    let found = if host.ends_with("-linux-gnu") {
        "the Rust toolchain is for a processor this version builds no Linux app for"
    } else {
        "the Rust toolchain is not one for glibc, the C library this version builds Linux apps for"
    };
    Row::fail(Check::CLibrary, found, hints::linux_target())
}

fn c_linker_row(machine: &Machine<'_>) -> Row {
    if tools::c_compiler(machine.system).is_some() {
        Row::ok(Check::CLinker, "cc found")
    } else {
        Row::fail(Check::CLinker, "cc not found", hints::c_compiler())
    }
}

/// The socket `WAYLAND_DISPLAY` names, looked for as the Wayland client library does: an absolute
/// path as it is, any other name inside `XDG_RUNTIME_DIR`, which must be absolute.
fn session_row(machine: &Machine<'_>) -> Row {
    let warn =
        |found: &str| Row::warn_with_fix(Check::WaylandSession, found, hints::wayland_session());
    let Some(display) = set_variable(machine, "WAYLAND_DISPLAY") else {
        return warn(if set_variable(machine, "DISPLAY").is_some() {
            "this is an X11 session, and this version's apps run on Wayland only"
        } else {
            "no Wayland session here; an app exits with code 4 without one"
        });
    };
    let is_absolute = |path: &Path| {
        path.to_str()
            .is_some_and(|text| tools::is_absolute_entry(machine.os, text))
    };
    let socket = if is_absolute(&display) {
        Some(display)
    } else {
        set_variable(machine, "XDG_RUNTIME_DIR")
            .filter(|folder| is_absolute(folder))
            .map(|folder| folder.join(display))
    };
    if socket.is_some_and(|socket| machine.system.exists(&socket)) {
        Row::ok(Check::WaylandSession, "found")
    } else {
        warn("WAYLAND_DISPLAY names no socket that exists")
    }
}

/// The value of variable `name` as a path, when it is set and not empty.
pub(super) fn set_variable(machine: &Machine<'_>, name: &str) -> Option<PathBuf> {
    machine
        .system
        .var(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Never fails: which protocols a compositor has is read over a Wayland connection only.
/// `XDG_CURRENT_DESKTOP` is a list with `:` between its names (`ubuntu:GNOME`).
fn compositor_row(machine: &Machine<'_>) -> Row {
    let value = machine
        .system
        .var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default();
    let value = value.to_string_lossy();
    let known = COMPOSITORS.into_iter().find(|known| {
        value
            .split(':')
            .any(|name| name.eq_ignore_ascii_case(known))
    });
    Row::ok(Check::Compositor, known.unwrap_or("other"))
}

fn libraries_row(machine: &Machine<'_>) -> Row {
    let check = Check::RuntimeLibraries;
    let Some(ldconfig) = tools::ldconfig(machine.system) else {
        return Row::warn(check, "not checked: no ldconfig in /sbin or /usr/sbin");
    };
    let mut found = [false; RUNTIME_LIBRARIES.len()];
    let listed = machine.each_line(&ldconfig, &["-p"], &mut |line| {
        for (is_found, (name, _)) in found.iter_mut().zip(RUNTIME_LIBRARIES) {
            *is_found |= lists_library(line, name);
        }
    });
    if !listed {
        return Row::warn(check, "not checked: ldconfig -p failed");
    }
    let missing: Vec<(&str, &str)> = RUNTIME_LIBRARIES
        .into_iter()
        .zip(found)
        .filter_map(|(library, is_found)| (!is_found).then_some(library))
        .collect();
    let (names, packages): (Vec<&str>, Vec<&str>) = missing.into_iter().unzip();
    if names.is_empty() {
        return Row::ok(check, names_list(&RUNTIME_LIBRARIES.map(|(name, _)| name)));
    }
    Row::warn_with_fix(
        check,
        format!(
            "missing: {}; an app needs each of them to start",
            names_list(&names)
        ),
        hints::linux_packages(&packages),
    )
}

/// Whether `line` of `ldconfig -p` (`<name> (<flags>) => <path>`) lists library `name` for a
/// 64-bit processor.
fn lists_library(line: &str, name: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix(name) else {
        return false;
    };
    let Some((flags, _)) = rest
        .strip_prefix(" (")
        .and_then(|rest| rest.split_once(')'))
    else {
        return false;
    };
    flags
        .split([',', ' '])
        .any(|flag| LIBRARY_PROCESSORS.contains(&flag))
}

/// The drivers by the names of their manifests; no manifest is read. A folder that is not there or
/// cannot be listed holds none. Mesa's package holds the manifests of all its drivers, so files
/// alone do not say that a graphics device is there.
fn driver_row(machine: &Machine<'_>) -> Row {
    let check = Check::VulkanDriver;
    let manifests: Vec<String> = DRIVER_FOLDERS
        .iter()
        .flat_map(|folder| names_in(machine, folder))
        .filter(|name| name.ends_with(".json"))
        .collect();
    let warn = |found: &str| Row::warn_with_fix(check, found, hints::vulkan_driver());
    if manifests.is_empty() {
        return warn("no driver file; an app exits with code 3 when no Vulkan device draws");
    }
    let hardware = manifests
        .iter()
        .filter(|name| !name.starts_with(LAVAPIPE))
        .count();
    if !names_in(machine, DEVICE_FOLDER)
        .iter()
        .any(|name| name.starts_with(RENDER_NODE))
    {
        let effect = if hardware < manifests.len() {
            "an app draws on the processor"
        } else {
            "an app exits with code 3 when no Vulkan device draws"
        };
        return Row::warn(
            check,
            format!(
                "{} and no graphics device (no render node in {DEVICE_FOLDER}); {effect}",
                driver_files(manifests.len())
            ),
        );
    }
    if hardware == 0 {
        return warn("Mesa's lavapipe only, which draws on the processor");
    }
    Row::ok(check, driver_files(hardware))
}

fn driver_files(count: usize) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} driver file{plural}")
}

/// The names in `folder`; none for one that is not there or cannot be listed.
fn names_in(machine: &Machine<'_>, folder: &str) -> Vec<String> {
    machine
        .system
        .list_dir(Path::new(folder))
        .unwrap_or_default()
        .into_iter()
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// `fc-list` prints one line for each font.
fn fonts_row(machine: &Machine<'_>) -> Row {
    let Some(list) = tools::font_list(machine.system) else {
        return Row::warn(Check::Fonts, "not checked: fc-list not found");
    };
    let mut count = 0_usize;
    let listed = machine.each_line(&list, &[], &mut |line| {
        count += usize::from(!line.trim().is_empty());
    });
    if !listed {
        return Row::warn(Check::Fonts, "not checked: fc-list failed");
    }
    match count {
        0 => Row::warn_with_fix(
            Check::Fonts,
            "none; an app exits with code 2 without one",
            hints::linux_fonts(),
        ),
        1 => Row::ok(Check::Fonts, "1 font"),
        _ => Row::ok(Check::Fonts, format!("{count} fonts")),
    }
}

fn loader_row(machine: &Machine<'_>) -> Row {
    let set: Vec<&str> = LOADER_VARIABLES
        .into_iter()
        .filter(|name| set_variable(machine, name).is_some())
        .collect();
    let (verb, them) = match set.len() {
        0 => return Row::ok(Check::LoaderVariables, "none set"),
        1 => ("is", "it names"),
        _ => ("are", "they name"),
    };
    Row::warn(
        Check::LoaderVariables,
        format!(
            "{} {verb} set: libraries, Vulkan drivers or Vulkan layers may load from a place {them}",
            names_list(&set)
        ),
    )
}
