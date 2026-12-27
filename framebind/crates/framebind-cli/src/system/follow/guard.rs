//! The guard of a followed run: a small `/bin/sh` that stops the tools of the run when the tool
//! ends in any way.
//!
//! The tool installs no signal handler (it has no dependency and forbids `unsafe`), so a SIGINT
//! or SIGTERM sent to the tool alone, as an editor's stop button does, ends it at once. The
//! guard is the tool's answer: it blocks reading a pipe whose only writer is the tool, and the
//! operating system closes that pipe when the tool ends, whatever ended it. At the end of its
//! input the guard sends SIGTERM to the process group of each tool.
//!
//! What holds, exactly:
//!
//! - Each tool runs in a process group of its own (the caller starts it so), and the guard
//!   signals the group, `kill -s TERM -- -<id>`, not the process. Each tool's own children are in
//!   its group and get the signal too. The ids pass [`ProcessId`], so a signal never goes to the
//!   caller's own group or to every process.
//! - The system does not give a group's id to another process while the group has a member. Once
//!   a tool was waited for and its group is empty, the id is free, so the tool tells the guard
//!   at once that it ended (`app-ended`, `log-ended`) and the guard never signals that group again.
//!   One gap stays: if the tool itself is killed between that wait and the word, and the system
//!   has given the id to a new group by then, the guard signals the wrong one. A child that the ended
//!   tool left in its group is not signalled either.
//! - A terminal's Ctrl-C reaches the tool's foreground group only, so it ends the tool, and
//!   then the guard (in a group of its own, which the Ctrl-C does not reach) ends the tools.
//! - The tool also uses the guard to stop the tool that did not end first: it writes `app` or
//!   `log`, and the guard stops that group and keeps reading, so a later end of the tool still
//!   ends the other group. The tool writes `done` before it closes the pipe on a normal end,
//!   and the guard then sends nothing.
//! - A tool that ignores SIGTERM is not ended by the guard, which sends nothing stronger.

use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};

use super::process_id::ProcessId;

/// The shell that reads the guard's pipe. Only this module names it, as `real.rs` names the
/// host's rules for the port.
const SHELL: &str = "/bin/sh";

/// The guard's whole program: words from the pipe until it ends. `$1` is the app's process group
/// and `$2` the log's, both as [`ProcessId::group`] writes them. `app-ended` and `log-ended`
/// forget a group; `done` leaves without a signal; the end of input, which is the tool ending,
/// stops the groups not forgotten.
const SCRIPT: &str = "app=$1 log=$2\n\
                      stop() { if [ -n \"$1\" ]; then kill -s TERM -- \"$1\"; fi; }\n\
                      while IFS= read -r word; do\n\
                      case \"$word\" in\n\
                      app) stop \"$app\" ;;\n\
                      log) stop \"$log\" ;;\n\
                      app-ended) app= ;;\n\
                      log-ended) log= ;;\n\
                      done) exit 0 ;;\n\
                      esac\n\
                      done\n\
                      stop \"$app\"\n\
                      stop \"$log\"\n";

/// The tool a word to the guard is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    App,
    Log,
}

impl Stop {
    fn word(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Log => "log",
        }
    }
}

/// The running guard. Dropping it without [`Guard::finish`] closes its pipe, which is what the
/// tool's end does: both groups are stopped.
pub(super) struct Guard {
    shell: Child,
    input: Option<ChildStdin>,
}

impl Guard {
    /// Starts the guard for the tools whose process group ids are `app` and `log` (each tool's
    /// own id, as each was started as the leader of a group of its own). A run of one tool
    /// gives the same id twice. An id that [`ProcessId`] refuses starts no guard.
    pub(super) fn arm(app: u32, log: u32) -> io::Result<Self> {
        let app = ProcessId::new(app)?;
        let log = ProcessId::new(log)?;
        let mut shell = Command::new(SHELL)
            .args(["-c", SCRIPT, "sh"])
            .arg(app.group())
            .arg(log.group())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        let input = shell.stdin.take();
        Ok(Self { shell, input })
    }

    /// Tells the guard to stop the group `stop` names; it goes on reading.
    pub(super) fn send(&mut self, stop: Stop) -> io::Result<()> {
        self.write(stop.word())
    }

    /// Tells the guard that the tool `ended` names has ended and was waited for: its group is
    /// never signalled again.
    pub(super) fn forget(&mut self, ended: Stop) -> io::Result<()> {
        self.write(&format!("{}-ended", ended.word()))
    }

    /// Tells the guard the run ended well, so it stops nothing, and waits for it to end.
    pub(super) fn finish(mut self) {
        drop(self.write("done"));
        drop(self.input.take());
        drop(self.shell.wait());
    }

    /// What the tool's end does to the guard: its pipe closes with no word, and the guard stops
    /// both groups. A test waits for the guard, so the signals are posted when this returns.
    #[cfg(test)]
    pub(super) fn end_like_the_tool(mut self) {
        drop(self.input.take());
        drop(self.shell.wait());
    }

    fn write(&mut self, word: &str) -> io::Result<()> {
        let input = self
            .input
            .as_mut()
            .ok_or_else(|| io::Error::other("the guard is closed"))?;
        input.write_all(format!("{word}\n").as_bytes())
    }
}
