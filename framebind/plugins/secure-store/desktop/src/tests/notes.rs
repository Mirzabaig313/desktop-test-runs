//! What a run on Windows tells its script. No test prints: the crate's sources hold no call that
//! does.

use std::env;
use std::fs::OpenOptions;
use std::io::Write;

/// The file that the lines go to. Without it nothing is written.
const NOTES: &str = "FRAMEBIND_STORE_NOTES";

/// Adds `line` to the notes: a code, a count or a fixed word, never a name, a path or a value.
pub(crate) fn note(line: &str) {
    let Some(notes) = env::var_os(NOTES) else {
        return;
    };
    let mut options = OpenOptions::new();
    let mut file = options
        .append(true)
        .create(true)
        .open(notes)
        .expect("the notes can be written");
    writeln!(file, "{line}").expect("the notes can be written");
}
