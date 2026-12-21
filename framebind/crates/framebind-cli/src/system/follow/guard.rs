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
//!   signals the group, `kill -s TERM -- -<id>`, not the process. A group id is not given to
//!   another process while the group has a member, so a tool that ended and was waited for
//!   (whose id is free again) is not signalled by mistake: no group, no signal. Each tool's own
//!   children are in its group and get the signal too.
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

/// The shell that reads the guard's pipe. Only this module names it, as `real.rs` names the
/// host's rules for the port.
const SHELL: &str = "/bin/sh";

/// The guard's whole program: words from the pipe until it ends. `$1` is the app's process group
/// and `$2` the log's, both numbers the tool wrote itself. `done` leaves without a signal; the
/// end of input, which is the tool ending, stops both groups.
const SCRIPT: &str = "while IFS= read -r word; do\n\
                      case \"$word\" in\n\
                      app) kill -s TERM -- \"-$1\" ;;\n\
                      log) kill -s TERM -- \"-$2\" ;;\n\
                      done) exit 0 ;;\n\
                      esac\n\
                      done\n\
                      kill -s TERM -- \"-$1\" \"-$2\"\n";

/// What the guard is told to end.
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
    /// gives the same id twice.
    pub(super) fn arm(app: u32, log: u32) -> io::Result<Self> {
        let mut shell = Command::new(SHELL)
            .args(["-c", SCRIPT, "sh"])
            .arg(app.to_string())
            .arg(log.to_string())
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
