//! The steps, and the notes and commands between the user and the app.

mod system;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use framebind_plugin_notifications_desktop::forget_registration;
use start_app::{APP_ID, HEADLINE, NOTIFICATION, PLACE, TITLE, folder};

/// How long Windows and the app may take for a step. A hang guard only.
const MAX_STEP: Duration = Duration::from_secs(40);

/// Longer than all the steps, and longer than a copy of the app lives.
const MAX_LIFE: Duration = Duration::from_secs(400);

/// Lines of the host's log that say that a part of the start went wrong.
const FAULTS: [&str; 5] = [
    "limit=folders",
    "limit=app_id",
    "limit=dpi_awareness",
    "warning=AppId",
    "warning=ComApartment",
];

type Outcome = Result<(), String>;

/// The app that was started by hand, while it runs.
#[derive(Default)]
struct User {
    app: Option<Child>,
}

pub fn main() {
    thread::spawn(|| {
        thread::sleep(MAX_LIFE);
        println!("start-user: it took longer than {MAX_LIFE:?}");
        std::process::exit(1);
    });
    let mut user = User::default();
    let mut failed = false;
    for (name, step) in [
        (
            "nothing of an earlier run",
            User::prepare as fn(&mut User) -> Outcome,
        ),
        ("an app gets its folders", User::starts_with_folders),
        ("an app posts a notification", User::posts),
        (
            "a click reaches the running app",
            User::clicks_the_running_app,
        ),
        ("clear empties the center", User::clears),
        ("settings and a secret share the folder", User::keeps_both),
        ("a click starts the app again", User::clicks_after_the_end),
        ("no process stays", User::leaves_no_process),
    ] {
        if failed {
            println!("start-user: {name} ... not run");
            continue;
        }
        match step(&mut user) {
            Ok(()) => println!("start-user: {name} ... ok"),
            Err(why) => {
                failed = true;
                println!(
                    "start-user: {name} ... FAILED: {}",
                    why.replace('\n', " | ")
                );
            }
        }
    }
    if let Ok(log) = fs::read_to_string(log_file()) {
        for line in log.lines() {
            println!("app log| {line}");
        }
    }
    let cleaned = user.clean_up();
    if let Err(why) = &cleaned {
        println!("start-user: the clean-up ... FAILED: {why}");
    }
    if failed || cleaned.is_err() {
        std::process::exit(1);
    }
    println!("start-user: all steps ... ok");
}

impl User {
    fn prepare(&mut self) -> Outcome {
        forget_registration(APP_ID).map_err(|e| format!("the keys: {e:?}"))?;
        remove(&folder())?;
        remove(&app_folder()?)?;
        fs::create_dir(folder()).map_err(|e| format!("the notes' folder: {:?}", e.kind()))?;
        system::enter()
    }

    fn starts_with_folders(&mut self) -> Outcome {
        let log = File::create(log_file()).map_err(|e| format!("a log: {:?}", e.kind()))?;
        let app = Command::new(program())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .spawn()
            .map_err(|e| format!("the app does not start: {:?}", e.kind()))?;
        let pid = app.id();
        self.app = Some(app);
        self.wait("its settings are asked for", || {
            !told("settings", pid).is_empty()
        })?;
        same("the app's folders", &told("folders", pid), "given")?;
        same(
            "the settings of a new app",
            &told("settings", pid),
            "Ok(None)",
        )?;
        self.wait("its window", || system::window_of(pid).is_some())?;
        let log = fs::read_to_string(log_file()).unwrap_or_default();
        let faults: Vec<&str> = log.lines().filter(|line| FAULTS.contains(line)).collect();
        if faults.is_empty() {
            Ok(())
        } else {
            Err(format!("the host's log has {faults:?}"))
        }
    }

    fn posts(&mut self) -> Outcome {
        let pid = self.pid()?;
        same("the show", &self.ask("show", "shown", pid)?, "Ok(())")?;
        self.wait("the center has it", || {
            system::center().is_ok_and(|toasts| !toasts.is_empty())
        })?;
        let toasts = system::center()?;
        println!("start-user: the center has {toasts:?}");
        if toasts.len() != 1 || !toasts[0].contains(HEADLINE) {
            return Err(format!("the center has {toasts:?}"));
        }
        let name = system::name_on_a_toast()?;
        println!("start-user: the name on a toast is {name:?}");
        same("the name on a toast", &name, TITLE)
    }

    fn clicks_the_running_app(&mut self) -> Outcome {
        let pid = self.pid()?;
        let start = Instant::now();
        self.click()?;
        self.wait("the app hears the click", || !told("tap", pid).is_empty())?;
        println!(
            "start-user: a running app heard the click after {:?}",
            start.elapsed()
        );
        println!(
            "start-user: its window is in front: {}",
            system::is_in_front(pid)
        );
        same(
            "the click",
            &told("tap", pid),
            &format!("{NOTIFICATION} {PLACE}"),
        )?;
        count("the copies of the app", &starts(), 1)
    }

    fn clears(&mut self) -> Outcome {
        let pid = self.pid()?;
        // A click takes the toast out of the center by itself or not: one is there to be cleared.
        fs::remove_file(folder().join("notes.txt")).map_err(|e| format!("{:?}", e.kind()))?;
        same(
            "the second show",
            &self.ask("show", "shown", pid)?,
            "Ok(())",
        )?;
        self.wait("the center has it", || {
            system::center().is_ok_and(|toasts| toasts.len() == 1)
        })?;
        same("the clear", &self.ask("clear", "cleared", pid)?, "Ok(())")?;
        self.wait("the center is empty", || {
            system::center().is_ok_and(|toasts| toasts.is_empty())
        })
    }

    fn keeps_both(&mut self) -> Outcome {
        let pid = self.pid()?;
        let app = app_folder()?;
        let secret = app.join("secure-store").join("s-test-token.blob");
        let settings = app.join("no_backup/framebind-settings/app.settings");
        same(
            "a setting and a secret",
            &self.ask("store", "store", pid)?,
            "Ok(())",
        )?;
        let before =
            fs::read(&settings).map_err(|e| format!("no settings file: {:?}", e.kind()))?;
        if !secret.is_file() {
            return Err("the secret is not in the app's folder".to_owned());
        }
        same(
            "the store's clear",
            &self.ask("empty", "empty", pid)?,
            "Ok(())",
        )?;
        if secret.exists() {
            return Err("the secret's file is still there".to_owned());
        }
        match fs::read(&settings) {
            Ok(after) if after == before => Ok(()),
            Ok(_) => Err("the settings file changed".to_owned()),
            Err(e) => Err(format!("the settings file is gone: {:?}", e.kind())),
        }
    }

    fn clicks_after_the_end(&mut self) -> Outcome {
        let pid = self.pid()?;
        // The last show was cleared; this one stays while nobody runs.
        let notes = folder().join("notes.txt");
        fs::remove_file(notes).map_err(|e| format!("the notes: {:?}", e.kind()))?;
        same("the third show", &self.ask("show", "shown", pid)?, "Ok(())")?;
        self.close(pid)?;
        let status = self
            .app
            .take()
            .ok_or("no app")?
            .wait()
            .map_err(|e| format!("{:?}", e.kind()))?;
        if !status.success() {
            return Err(format!("the app's end: {status}"));
        }
        self.wait("the center has it with no app", || {
            system::center().is_ok_and(|toasts| toasts.len() == 1)
        })?;
        let start = Instant::now();
        self.click()?;
        println!(
            "start-user: Windows started the app within {:?}",
            start.elapsed()
        );
        self.wait("the started app hears the click", || {
            notes_of("tap ")
                .iter()
                .any(|line| line.ends_with(&format!(" {NOTIFICATION} {PLACE}")))
        })?;
        let started = starts();
        count("the copies that Windows started", &started, 1)?;
        let new = started[0]
            .split(' ')
            .nth(1)
            .and_then(|pid| pid.parse::<u32>().ok());
        let new = new.ok_or("a start with no number")?;
        if new == pid {
            return Err("the old process heard it".to_owned());
        }
        same("why it started", &told("start", new), "for-a-click")?;
        same("its folders", &told("folders", new), "given")?;
        same(
            "the setting of before",
            &told("settings", new),
            "Ok(Some(true))",
        )?;
        count("the clicks it heard", &notes_of("tap "), 1)?;
        self.wait("its window", || system::window_of(new).is_some())?;
        println!(
            "start-user: its window is in front: {}",
            system::is_in_front(new)
        );
        self.close(new)?;
        self.wait("its end", || {
            system::processes("start-app.exe").is_ok_and(|running| running == 0)
        })
    }

    fn leaves_no_process(&mut self) -> Outcome {
        self.wait("no copy runs", || {
            system::processes("start-app.exe").is_ok_and(|running| running == 0)
        })?;
        count("copies that nobody closed", &notes_of("late "), 0)
    }

    fn pid(&self) -> Result<u32, String> {
        self.app
            .as_ref()
            .map(Child::id)
            .ok_or_else(|| "no app runs".to_owned())
    }

    /// Gives the app a command, and what it wrote down of it.
    fn ask(&mut self, command: &str, answer: &str, pid: u32) -> Result<String, String> {
        let file = folder().join(format!("{command}-{pid}"));
        fs::write(file, "").map_err(|e| format!("a command: {:?}", e.kind()))?;
        self.wait(command, || !told(answer, pid).is_empty())?;
        Ok(told(answer, pid))
    }

    fn click(&mut self) -> Outcome {
        system::click(&format!("1;{NOTIFICATION};{PLACE}"))
    }

    fn close(&mut self, pid: u32) -> Outcome {
        let window = system::window_of(pid).ok_or("the app has no window")?;
        system::close(window)
    }

    /// Waits until `is_so`; an app that ended meanwhile is told at once.
    fn wait(&mut self, what: &str, is_so: impl Fn() -> bool) -> Outcome {
        let start = Instant::now();
        while !is_so() {
            if let Some(app) = &mut self.app
                && let Ok(Some(status)) = app.try_wait()
            {
                return Err(format!("{what}: the app ended with {status}"));
            }
            if start.elapsed() > MAX_STEP {
                return Err(format!(
                    "{what}: not within {MAX_STEP:?}; notes: {:?}",
                    notes_of("")
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    /// Ends every copy and takes away what the app left, after a failure too.
    fn clean_up(&mut self) -> Outcome {
        if let Some(mut app) = self.app.take() {
            let _ = app.kill();
            let _ = app.wait();
        }
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", "start-app.exe"])
            .output();
        let keys = forget_registration(APP_ID).map_err(|e| format!("the keys: {e:?}"));
        remove(&app_folder()?)?;
        remove(&folder())?;
        keys
    }
}

fn program() -> PathBuf {
    folder().with_file_name("start-app.exe")
}

fn log_file() -> PathBuf {
    folder().join("app.log")
}

/// The app's one folder: its id in lower case in the local app data.
fn app_folder() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?;
    Ok(Path::new(&local).join(APP_ID.to_lowercase()))
}

fn remove(folder: &Path) -> Outcome {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("a folder stays: {:?}", e.kind()))
        }
        _ => Ok(()),
    }
}

/// The lines of the notes that start with `start`.
fn notes_of(start: &str) -> Vec<String> {
    let notes = fs::read_to_string(folder().join("notes.txt")).unwrap_or_default();
    notes
        .lines()
        .filter(|line| line.starts_with(start))
        .map(str::to_owned)
        .collect()
}

fn starts() -> Vec<String> {
    notes_of("start ")
}

/// What the process `pid` wrote down last under `word`; empty when nothing.
fn told(word: &str, pid: u32) -> String {
    let start = format!("{word} {pid} ");
    let last = notes_of(&start).pop();
    last.map_or_else(String::new, |line| line[start.len()..].to_owned())
}

fn same(what: &str, is: &str, wanted: &str) -> Outcome {
    if is == wanted {
        Ok(())
    } else {
        Err(format!("{what} is {is}, wanted {wanted}"))
    }
}

fn count(what: &str, lines: &[String], wanted: usize) -> Outcome {
    if lines.len() == wanted {
        Ok(())
    } else {
        Err(format!("{what}: {lines:?}, wanted {wanted}"))
    }
}
