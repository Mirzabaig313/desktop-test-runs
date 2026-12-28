//! Stops the tools of a followed run when `framebind` itself ends in any way.
//!
//! `framebind` has no signal handler, since that needs `unsafe`. The guard is a small shell that
//! reads a pipe only `framebind` writes to. The system closes the pipe when `framebind` ends, and
//! the guard then sends SIGTERM to the process group of each tool.
//!
//! - Each tool leads its own process group, so its children get the signal too, and a Ctrl-C in the
//!   terminal does not reach it directly.
//! - A group's id can be used again once the group is empty. `framebind` tells the guard as soon
//!   as it has waited for a tool, and the guard forgets that group. If `framebind` is killed
//!   between the two and the id was reused, the guard signals the wrong group.
//! - A tool that ignores SIGTERM keeps running.

use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};

use super::process_id::ProcessId;

/// The guard's program runs in it.
const SHELL: &str = "/bin/sh";

/// Reads words from the pipe. `$1` is the app's process group and `$2` the log's. `app` and `log`
/// stop a group, `app-ended` and `log-ended` forget one, and `done` ends the guard without a
/// signal. At the end of the input both groups are stopped.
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

/// The tool a word is about.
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

/// The running guard. Dropping it without [`Guard::finish`] stops both groups.
pub(super) struct Guard {
    shell: Child,
    input: Option<ChildStdin>,
}

impl Guard {
    /// Starts the guard for two process groups. With one tool, both ids are the same.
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

    /// Stops one group.
    pub(super) fn send(&mut self, stop: Stop) -> io::Result<()> {
        self.write(stop.word())
    }

    /// Forgets the group of a tool that was waited for.
    pub(super) fn forget(&mut self, ended: Stop) -> io::Result<()> {
        self.write(&format!("{}-ended", ended.word()))
    }

    /// Ends the guard without a signal.
    pub(super) fn finish(mut self) {
        drop(self.write("done"));
        drop(self.input.take());
        drop(self.shell.wait());
    }

    /// Closes the pipe as the end of `framebind` does, and waits until the guard has sent its
    /// signals.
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
