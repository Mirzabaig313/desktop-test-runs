//! `FRAMEBIND_RENDERER` does nothing in an app: only a build with the crate's `lab` feature reads it.
//! The config here allows the lab override, as one could in a build where another crate turned on the
//! renderer's `lab` feature, so what refuses the value is this crate's own feature.
//!
//! This binary sees the crate as an app does, without its `cfg(test)` code. A build of the whole
//! workspace has the feature on, for the gallery, and then the same run shows the value taken.
#![cfg(target_os = "linux")]

use std::process::Command;

use framebind_host::{AppConfig, ZeroOnFreeChoice};
use framebind_render::renderer_config::RendererConfig;

/// The variable that makes this test binary, run again as a child, start the host.
const CHILD: &str = "FRAMEBIND_LINUX_LAB_CHILD";

fn app() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
        .with_renderer(RendererConfig::new().with_lab_override(true))
}

#[test]
fn the_lab_variable_is_read_with_the_feature_only() {
    if std::env::var_os(CHILD).is_some() {
        std::process::exit(framebind_linux::run(app, ZeroOnFreeChoice::On));
    }
    // `display=x11` ends a host that reads the variable before anything else starts, and
    // `nonsense=1` is counted. The child has no compositor to reach, so it ends either way.
    let output = Command::new(std::env::current_exe().expect("the test binary's path"))
        .args([
            "--exact",
            "the_lab_variable_is_read_with_the_feature_only",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("FRAMEBIND_RENDERER", "display=x11,nonsense=1")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env("XDG_RUNTIME_DIR", "/nonexistent")
        .output()
        .expect("the test binary runs again");
    let stderr = String::from_utf8(output.stderr).expect("the lines are UTF-8");
    // The start failed on its own, with a line of the host's, so the run got past the variable.
    assert!(stderr.contains("start_error="), "{stderr}");
    for line in ["start_error=X11Unavailable", "warning=RendererProp"] {
        assert_eq!(
            stderr.contains(line),
            cfg!(feature = "lab"),
            "{line}: {stderr}"
        );
    }
}
