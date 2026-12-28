//! A platform half that wraps its plugin's engine must pass on every method of `PlatformHalf` that
//! the engine has. The trait's methods have empty default bodies, so a wrapper that forgets one
//! compiles. This scans the sources in the repository.

use std::fs;
use std::path::Path;

/// The methods in the file's `impl PlatformHalf for`. `None` without the file or the `impl`.
fn methods(path: &Path) -> Option<Vec<String>> {
    let source = fs::read_to_string(path).ok()?;
    let body = source.split_once(" PlatformHalf for ")?.1;
    let body = body.split_once("\n}\n")?.0;
    let names = body.lines().filter_map(|line| {
        let name = line.strip_prefix("    fn ")?.split_once('(')?.0;
        Some(name.to_owned())
    });
    Some(names.collect())
}

#[test]
fn a_half_passes_on_what_its_engine_has() {
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let mut looked_at = 0;
    for plugin in fs::read_dir(plugins).expect("the repository's plugins") {
        let plugin = plugin.expect("a folder").path();
        let Some(engine) = methods(&plugin.join("rust/src/platform/engine.rs")) else {
            continue;
        };
        for system in ["apple", "desktop"] {
            let path = plugin.join(system).join("src/half.rs");
            let Some(half) = methods(&path) else {
                continue;
            };
            looked_at += 1;
            for method in &engine {
                assert!(half.contains(method), "{}: `{method}`", path.display());
            }
        }
    }
    assert!(looked_at >= 8, "the scan finds the halves: {looked_at}");
}
