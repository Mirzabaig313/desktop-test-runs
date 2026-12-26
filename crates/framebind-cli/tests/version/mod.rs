//! The tool's pins as `framebind --version` prints them, for the integration tests that compare
//! against them or answer with them: one copy, included (`mod version;`) by each test that
//! needs it.

use std::process::Command;

/// The value of the `--version` line whose first word is `label`.
pub fn pin(label: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_framebind"))
        .arg("--version")
        .output()
        .expect("the framebind binary runs");
    assert!(output.status.success(), "framebind --version exits 0");
    let text = String::from_utf8(output.stdout).expect("--version prints UTF-8");
    text.lines()
        .find_map(|line| line.strip_prefix(label)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("framebind --version prints no `{label}` line"))
        .to_owned()
}
