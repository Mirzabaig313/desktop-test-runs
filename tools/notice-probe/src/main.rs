//! What Windows does with a notification of a program that has no package.
//!
//! `notice-probe` asks everything by itself, for a machine nobody sits at. `notice-probe person`
//! stops where somebody has to look or click. `notice-probe clean` takes away what a run that was
//! ended from outside left behind; both others do that at their end, also when a step failed.
//!
//! The program copies itself into a folder of its own, gives the copy an icon, and runs each step
//! as a process of that copy, so "the program ended" is true between two steps. Every step writes
//! its lines into one log there, which is printed as it grows.

mod screen;
mod server;
mod setup;
mod toast;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use std::{env, io, thread};

use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::UI::Shell::{IsUserAnAdmin, SHQueryUserNotificationState};

/// The app ids: with neither registration, with the registry keys, with the Start menu shortcut,
/// and with both.
pub const BARE: &str = "Example.NoticeProbe.Bare";
pub const KEYS: &str = "Example.NoticeProbe.Keys";
pub const LINK: &str = "Example.NoticeProbe.Link";
pub const BOTH: &str = "Example.NoticeProbe.Both";
pub const IDS: [&str; 4] = [BARE, KEYS, LINK, BOTH];

/// How long one step may take.
const STEP_LIMIT: Duration = Duration::from_secs(90);

/// The folder of the copy, its log and its picture.
pub fn folder() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA is set");
    Path::new(&base).join("NoticeProbe")
}

/// One line into the log. Several processes write it, each line with one append.
pub fn log(line: &str) {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder().join("log.txt"));
    match file {
        Ok(mut file) => {
            let _ = file.write_all(format!("{line}\n").as_bytes());
        }
        Err(_) => println!("{line}"),
    }
}

/// The result of one call, as its HRESULT and what Windows says of it.
pub fn told<T>(what: &str, result: &windows_core::Result<T>) {
    match result {
        Ok(_) => log(&format!("{what}: 0x00000000")),
        Err(error) => {
            let code = error.code().0;
            log(&format!("{what}: 0x{code:08X} {}", error.message().trim()));
        }
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if words.iter().any(|w| w.eq_ignore_ascii_case("-Embedding")) {
        return server::run();
    }
    match words[..] {
        ["step", name, id, prefix] => step(name, id, prefix),
        ["clean"] => finish(true),
        [] => run(all),
        ["person"] => run(person),
        _ => {
            eprintln!("usage: notice-probe [person | clean]");
            ExitCode::from(2)
        }
    }
}

/// One step, in a process of its own. The file at the end says that it came there.
fn step(name: &str, id: &str, prefix: &str) -> ExitCode {
    let result = match name {
        "show" => toast::show(id, prefix),
        "look" => toast::look(id, prefix),
        "remove" => toast::remove(id, prefix),
        "schedule" => toast::schedule(id, prefix),
        "scheduled" => toast::scheduled(id, prefix),
        "keep" => toast::keep(id, prefix),
        "call" => server::call(id, prefix),
        _ => return ExitCode::from(2),
    };
    if let Err(error) = &result {
        told::<()>(&format!("{prefix} STOPPED"), &Err(error.clone()));
    }
    let _ = File::create(folder().join("done"));
    ExitCode::SUCCESS
}

/// What a run knows: how much of the log it printed, and whether each step came to its end.
struct Run {
    printed: usize,
    whole: bool,
}

/// Takes everything away again when the run ends, on every path.
struct Clean;

impl Drop for Clean {
    fn drop(&mut self) {
        if finish(false) != ExitCode::SUCCESS {
            eprintln!("WARNING something is left, see above; run `notice-probe clean`");
        }
    }
}

fn run(questions: fn(&mut Run) -> io::Result<()>) -> ExitCode {
    if folder().exists() {
        eprintln!("an earlier run left its folder; run `notice-probe clean` first");
        return ExitCode::from(2);
    }
    let mut run = Run {
        printed: 0,
        whole: true,
    };
    let result = {
        let _clean = Clean;
        let result = setup::install()
            .and_then(|()| {
                facts();
                run.print();
                questions(&mut run)
            })
            .inspect_err(|error| log(&format!("STOPPED {error}")));
        run.print();
        result
    };
    let left = setup::left();
    if result.is_ok() && run.whole && left.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Clears what is there and says what stays.
fn finish(alone: bool) -> ExitCode {
    let lines = setup::remove_all();
    for line in &lines {
        println!("clean {line}");
    }
    let left = setup::left();
    if left.is_empty() {
        println!(
            "clean: nothing is left{}",
            if alone { "" } else { " of this run" }
        );
        ExitCode::SUCCESS
    } else {
        println!("clean LEFT BEHIND: {}", left.join(", "));
        ExitCode::FAILURE
    }
}

impl Run {
    fn text(&self) -> String {
        fs::read_to_string(folder().join("log.txt")).unwrap_or_default()
    }

    fn print(&mut self) {
        let text = self.text();
        print!("{}", text.get(self.printed..).unwrap_or_default());
        let _ = io::stdout().flush();
        self.printed = text.len();
    }

    fn said(&self, line: &str) -> bool {
        self.text().lines().any(|l| l == line)
    }

    /// Runs one step and prints its lines. `limited` runs it without administrator rights, by the
    /// system's `runas`, which does not wait and gives no exit code.
    fn step(&mut self, name: &str, id: &str, prefix: &str, limited: bool) -> io::Result<()> {
        let program = folder().join("notice-probe.exe");
        let done = folder().join("done");
        let _ = fs::remove_file(&done);
        let mut child = if limited {
            let line = format!("\"{}\" step {name} {id} {prefix}", program.display());
            Command::new("runas")
                .args(["/trustlevel:0x20000", &line])
                .spawn()?
        } else {
            Command::new(program)
                .args(["step", name, id, prefix])
                .spawn()?
        };
        let start = Instant::now();
        loop {
            let ended = child.try_wait()?;
            if done.exists() && ended.is_some() {
                break;
            }
            let crashed = !limited && ended.is_some_and(|status| !status.success());
            if crashed || start.elapsed() > STEP_LIMIT {
                let _ = child.kill();
                log(&format!("{prefix} BROKE OFF, exit {ended:?}"));
                self.whole = false;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        self.print();
        Ok(())
    }

    /// The first id whose toast was in the history, the keys' own first.
    fn working(&self) -> &'static str {
        let shown = |id: &&str| self.said(&format!("Q1-2 {id} history holds the toast: yes"));
        let found = [KEYS, BOTH, LINK].into_iter().find(shown);
        log(&match found {
            Some(id) => format!("the questions after this one use {id}"),
            None => format!("no registered id got into the history; {KEYS} goes on all the same"),
        });
        found.unwrap_or(KEYS)
    }
}

/// What kind of machine and session this is.
fn facts() {
    let mut session = 0;
    let known = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    told(&format!("machine session {session}"), &known);
    log(&format!("machine administrator: {}", unsafe {
        IsUserAnAdmin().as_bool()
    }));
    let state = unsafe { SHQueryUserNotificationState() };
    let value = state.as_ref().map_or(0, |state| state.0);
    // 5 is "accepts notifications"; 1 is "nobody there" (locked, a screen saver, no session).
    told(&format!("machine notification state {value}"), &state);
    log(&format!("machine UAC (EnableLUA): {:?}", setup::uac()));
}

fn all(run: &mut Run) -> io::Result<()> {
    // Each way of registering, and none, so that a "yes" of the others means something.
    for id in IDS {
        run.step("show", id, "Q1-2", false)?;
    }
    run.step("show", KEYS, "Q1-2-no-administrator", true)?;
    let id = run.working();
    run.print();
    run.step("remove", id, "Q4", false)?;
    run.step("schedule", id, "Q3", false)?;
    log("Q3 the program has ended; waiting 45 s");
    run.print();
    thread::sleep(Duration::from_secs(45));
    run.step("scheduled", id, "Q3-4", false)?;
    // COM reads no registration of the user's in a program with administrator rights where UAC is
    // off, so it is asked three times.
    run.step("call", id, "Q5-user-keys", false)?;
    run.step("call", id, "Q5-user-keys-no-administrator", true)?;
    setup::write_machine_class()?;
    run.step("call", id, "Q5-machine-keys", false)?;
    run.step("look", id, "Q7", false)
}

/// The questions that need eyes or a click.
fn person(run: &mut Run) -> io::Result<()> {
    for id in [KEYS, LINK, BOTH] {
        run.step("show", id, "Q1-2", false)?;
        pause(&format!(
            "Did a toast of {id} come up? Its name, and its icon (magenta is ours)?"
        ))?;
    }
    let id = run.working();
    run.print();
    run.step("keep", id, "tap", false)?;
    pause(
        "Its program has ended. Click the toast, or find it in the notification center and click it there",
    )?;
    // The program that was started waits for the call, and writes what it got.
    thread::sleep(Duration::from_secs(5));
    run.print();
    run.step("keep", id, "lock", false)?;
    pause("Lock the screen (Win+L), look at what it shows, unlock")?;
    run.step("schedule", id, "Q3", false)?;
    pause("Its program has ended. A toast has to come up within a minute; wait for it")?;
    run.step("scheduled", id, "Q3-4", false)?;
    run.step("remove", id, "Q4", false)?;
    pause("Open the notification center: is it empty of this program?")
}

fn pause(what: &str) -> io::Result<()> {
    println!("\n>>> {what}. Then press Enter.");
    io::stdin().read_line(&mut String::new()).map(|_| ())
}
