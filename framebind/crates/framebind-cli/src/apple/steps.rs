//! What every step of an Apple route shares: the build's folders, the tools it found, how a tool
//! runs (its command line on `-v`, its output kept in a log under the route's folder only when it
//! fails), and the lines the build prints.
//!
//! A tool's output is never printed. It is read for what the route checks and, when the tool
//! fails, kept in `<route folder>/<label>.log` for the developer, except for `codesign` with a
//! named identity, whose output names it (see `signing`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::exit::Failure;
use crate::output;
use crate::system::{Captured, ErrorTo, Invocation, System};
use crate::tools;

/// Where the build's own lines go: standard output for the progress lines and the result,
/// standard error for `-v`'s command lines. Tests give it two strings.
pub(crate) trait Console {
    /// Writes `text` to standard output.
    fn out(&self, text: &str) -> Result<(), Failure>;
    /// Writes `text` to standard error.
    fn err(&self, text: &str);
}

/// The terminal: the tool's own standard output and error.
pub(crate) struct Terminal;

impl Console for Terminal {
    fn out(&self, text: &str) -> Result<(), Failure> {
        output::write_out(text)
    }

    fn err(&self, text: &str) {
        output::write_error(text);
    }
}

/// The Mac's own tools a route runs, each found on the absolute `PATH` entries (`PlistBuddy` also
/// in `/usr/libexec`).
pub(super) struct Tools {
    found: BTreeMap<&'static str, PathBuf>,
}

impl Tools {
    /// Finds every tool in `names`; the first that is missing is exit 2 naming it, before any
    /// tool runs.
    pub(super) fn find(system: &dyn System, names: &[&'static str]) -> Result<Self, Failure> {
        let mut found = BTreeMap::new();
        for name in names {
            let path = match *name {
                "xcrun" => tools::xcrun(system),
                "cargo" => tools::cargo(system),
                "PlistBuddy" => tools::plist_buddy(system),
                "security" => tools::security(system),
                other => tools::apple_tool(system, other),
            };
            let path = path.ok_or_else(|| {
                Failure::setup(format!(
                    "{name} is not on PATH; framebind doctor shows what an Apple build needs"
                ))
            })?;
            found.insert(*name, path);
        }
        Ok(Self { found })
    }

    pub(super) fn path(&self, name: &str) -> &Path {
        self.found
            .get(name)
            .expect("the route looked this tool up before it ran")
    }
}

/// One route's run: the app's folder, the route's own folder under `target/apple/`, the profile
/// and the tools. A route clears and writes only its own folder.
pub(super) struct Build<'a> {
    pub(super) system: &'a dyn System,
    pub(super) console: &'a dyn Console,
    pub(super) verbose: bool,
    /// The app's root folder: where every tool runs.
    pub(super) folder: PathBuf,
    /// The route's folder, absolute.
    pub(super) out: PathBuf,
    /// The route's folder as a message names it, relative to the app: `target/apple/ios`.
    pub(super) rel_out: String,
    pub(super) release: bool,
    pub(super) tools: Tools,
}

impl Build<'_> {
    /// An invocation of the tool `name` in the app's folder.
    pub(super) fn tool_invocation(&self, name: &str) -> Invocation {
        self.tool_invocation_in(name, &self.folder)
    }

    /// An invocation of the tool `name` in `folder`.
    pub(super) fn tool_invocation_in(&self, name: &str, folder: &Path) -> Invocation {
        Invocation::new(self.tools.path(name), folder)
    }

    /// Prints `invocation`'s command line on standard error when `-v` was given.
    pub(super) fn announce(&self, invocation: &Invocation) {
        if self.verbose {
            self.console
                .err(&format!("{}\n", invocation.command_line()));
        }
    }

    /// Prints `text` and a line feed on standard output.
    pub(super) fn console_line(&self, text: &str) -> Result<(), Failure> {
        self.console.out(&format!("{text}\n"))
    }

    /// Prints `ok <step>`.
    pub(super) fn ok(&self, step: &str) -> Result<(), Failure> {
        self.console_line(&format!("ok {step}"))
    }

    /// The route's folder emptied and made again, so nothing an earlier build left can pass a
    /// check this one makes.
    pub(super) fn clear_out(&self) -> Result<(), Failure> {
        let cleared = self
            .system
            .remove_dir_all(&self.out)
            .and_then(|()| self.system.create_dir_all(&self.out));
        cleared.map_err(|_| {
            Failure::setup(format!(
                "{} cannot be emptied and made again; check that you may write in it",
                self.rel_out
            ))
        })
    }

    /// Runs the tool and keeps its output only when it fails. `label` names the log
    /// (`<label>.log`) and, before its first `-`, the tool in the message.
    pub(super) fn run_tool(
        &self,
        label: &str,
        invocation: Invocation,
    ) -> Result<Captured, Failure> {
        self.announce(&invocation);
        let captured = self
            .system
            .run(&invocation)
            .map_err(|_| Failure::step_failed(format!("{} cannot be run", tool_of(label))))?;
        if captured.status.succeeded() {
            return Ok(captured);
        }
        self.keep_log(label, &captured);
        Err(self.failed(label))
    }

    /// Runs the tool and hands its standard output line by line to `each`; a failed run is a
    /// failed step whose standard error is kept in the log. The result's standard error is what
    /// the tool printed, for a check that fails on the table it read.
    pub(super) fn lines(
        &self,
        label: &str,
        invocation: Invocation,
        error: ErrorTo,
        each: &mut dyn FnMut(&str),
    ) -> Result<Captured, Failure> {
        let captured = self.lines_any_status(label, invocation, error, each)?;
        if captured.status.succeeded() {
            return Ok(captured);
        }
        self.keep_log(label, &captured);
        Err(self.failed(label))
    }

    /// As [`Self::lines`] with the exit status left to the caller, for `nm`, which exits 1 on
    /// the bitcode objects of Rust's standard library while its table is complete.
    pub(super) fn lines_any_status(
        &self,
        label: &str,
        invocation: Invocation,
        error: ErrorTo,
        each: &mut dyn FnMut(&str),
    ) -> Result<Captured, Failure> {
        self.announce(&invocation);
        self.system
            .run_lines(&invocation, error, each)
            .map_err(|_| Failure::step_failed(format!("{} cannot be run", tool_of(label))))
    }

    /// The failed-step failure for `label`: the tool and where its output is.
    pub(super) fn failed(&self, label: &str) -> Failure {
        Failure::step_failed(format!(
            "{} failed; its output is in {}/{label}.log",
            tool_of(label),
            self.rel_out
        ))
    }

    /// Writes a failed run's output to `<route folder>/<label>.log`. A log that cannot be
    /// written is dropped: the step's own failure is what the developer needs.
    pub(super) fn keep_log(&self, label: &str, captured: &Captured) {
        let mut text = captured.output.clone();
        text.extend_from_slice(&captured.error);
        drop(
            self.system
                .write(&self.out.join(format!("{label}.log")), &text),
        );
    }

    /// Whether `plutil -extract <key> <format> -o - <file>` succeeds, its output dropped.
    pub(super) fn plutil_extract_ok(&self, key: &str, format: &str, file: &Path) -> bool {
        self.plutil_extract(key, format, file).is_some()
    }

    /// The text `plutil -extract <key> raw -o - <file>` prints, without its line ending; none when
    /// the key is not there.
    pub(super) fn plutil_extract_text(&self, key: &str, file: &Path) -> Option<String> {
        let captured = self.plutil_extract(key, "raw", file)?;
        let text = String::from_utf8_lossy(&captured.output);
        Some(text.trim_end_matches(['\n', '\r']).to_owned())
    }

    /// The result of `plutil -extract <key> <format> -o - <file>`; none when it fails.
    pub(super) fn plutil_extract(&self, key: &str, format: &str, file: &Path) -> Option<Captured> {
        let invocation = self
            .tool_invocation("plutil")
            .args(["-extract", key, format, "-o", "-"])
            .arg(file);
        self.announce(&invocation);
        let captured = self.system.run(&invocation).ok()?;
        captured.status.succeeded().then_some(captured)
    }
}

/// The tool a log label names: the text before its first `-`.
fn tool_of(label: &str) -> &str {
    label.split('-').next().unwrap_or(label)
}
