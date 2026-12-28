//! What the steps of an Apple build share: the folders, the tools, and how a tool runs. A tool's
//! output is written to `<label>.log` in the route's folder when the tool fails.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::exit::Failure;
use crate::output::Console;
use crate::system::{Captured, ErrorTo, Invocation, System};
use crate::tools;

/// The tools of a route.
pub(super) struct Tools {
    found: BTreeMap<&'static str, PathBuf>,
}

impl Tools {
    /// Finds every tool in `names`, so a missing one is refused before anything runs.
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

/// One run of a route. It writes only in its own folder.
pub(super) struct Build<'a> {
    pub(super) system: &'a dyn System,
    pub(super) console: &'a dyn Console,
    pub(super) verbose: bool,
    /// The app's root folder. Tools run in it.
    pub(super) folder: PathBuf,
    /// The route's folder.
    pub(super) out: PathBuf,
    /// The route's folder as messages name it, such as `target/apple/ios`.
    pub(super) rel_out: String,
    pub(super) release: bool,
    pub(super) tools: Tools,
}

impl Build<'_> {
    pub(super) fn tool_invocation(&self, name: &str) -> Invocation {
        self.tool_invocation_in(name, &self.folder)
    }

    pub(super) fn tool_invocation_in(&self, name: &str, folder: &Path) -> Invocation {
        Invocation::new(self.tools.path(name), folder)
    }

    pub(super) fn announce(&self, invocation: &Invocation) {
        if self.verbose {
            self.console
                .err(&format!("{}\n", invocation.command_line()));
        }
    }

    pub(super) fn console_line(&self, text: &str) -> Result<(), Failure> {
        self.console.out(&format!("{text}\n"))
    }

    pub(super) fn ok(&self, step: &str) -> Result<(), Failure> {
        self.console_line(&format!("ok {step}"))
    }

    /// Empties the route's folder, so no check can pass on an old file.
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

    /// Runs a tool and keeps its output when it fails. `label` names the log. Up to its first `-`
    /// it is the tool's name.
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

    /// As [`Self::run_tool`], with standard output handed over line by line.
    pub(super) fn lines(
        &self,
        label: &str,
        invocation: Invocation,
        each: &mut dyn FnMut(&str),
    ) -> Result<Captured, Failure> {
        let captured = self.lines_any_status(label, invocation, each)?;
        if captured.status.succeeded() {
            return Ok(captured);
        }
        self.keep_log(label, &captured);
        Err(self.failed(label))
    }

    /// As [`Self::lines`], for `nm`: it exits with 1 on the bitcode objects of Rust's standard
    /// library, though its table is complete.
    pub(super) fn lines_any_status(
        &self,
        label: &str,
        invocation: Invocation,
        each: &mut dyn FnMut(&str),
    ) -> Result<Captured, Failure> {
        self.announce(&invocation);
        self.system
            .run_lines(&invocation, ErrorTo::Kept, each)
            .map_err(|_| Failure::step_failed(format!("{} cannot be run", tool_of(label))))
    }

    /// The error for a tool whose output is in a log.
    pub(super) fn failed(&self, label: &str) -> Failure {
        Failure::step_failed(format!(
            "{} failed; its output is in {}/{label}.log",
            tool_of(label),
            self.rel_out
        ))
    }

    /// Writes a log. A log that cannot be written is ignored, since the step's own failure is
    /// reported.
    pub(super) fn keep_log(&self, label: &str, captured: &Captured) {
        let mut text = captured.output.clone();
        text.extend_from_slice(&captured.error);
        drop(
            self.system
                .write(&self.out.join(format!("{label}.log")), &text),
        );
    }

    /// Whether the property list `file` has `key`.
    pub(super) fn plutil_extract_ok(&self, key: &str, format: &str, file: &Path) -> bool {
        self.plutil_extract(key, format, file).is_some()
    }

    /// The text of `key` in the property list `file`.
    pub(super) fn plutil_extract_text(&self, key: &str, file: &Path) -> Option<String> {
        let captured = self.plutil_extract(key, "raw", file)?;
        let text = String::from_utf8_lossy(&captured.output);
        Some(text.trim_end_matches(['\n', '\r']).to_owned())
    }

    /// Runs `plutil -extract`. `None` when it fails.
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

/// `nm-launch` is a log of `nm`.
fn tool_of(label: &str) -> &str {
    label.split('-').next().unwrap_or(label)
}
