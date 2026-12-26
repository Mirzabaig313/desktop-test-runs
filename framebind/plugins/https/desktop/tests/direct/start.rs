//! The desktop gallery's start and its memory at rest, with and without the HTTPS half, under a
//! Wayland compositor. The two programs are built before, with the same flags, and named in
//! `FRAMEBIND_GALLERY_PLAIN` and `FRAMEBIND_GALLERY_HTTPS`; the second has the feature `lab-https`,
//! which registers the half and changes nothing else.
//!
//! `WAYLAND_DEBUG` has libwayland write each message, the renderer's too, on both sides alike. A frame
//! is handed over when the surface is committed with a buffer. It is presented when the compositor
//! answers that commit's frame callback, which only the compositor's own log shows: a program writes
//! an event when it reads it, and the renderer reads that answer before its second frame, which an app
//! at rest never draws. So the compositor runs with `WAYLAND_DEBUG=server`, and
//! `FRAMEBIND_COMPOSITOR_LOG` names its log. Both logs carry the machine's one clock.

use std::collections::VecDeque;
use std::env;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use super::numbers::{row, verdict};
use super::process::{Program, kib, load};

/// The starts of each program, after the warm-up.
const STARTS: usize = 20;
/// Names another number of starts.
const COUNT: &str = "FRAMEBIND_DIRECT_STARTS";
const WARM_UP: usize = 2;
/// The longest wait for a first frame, and then for the compositor's answer to it.
const MAX_WAIT: Duration = Duration::from_secs(20);
/// The lines a failure shows.
const SHOWN: usize = 30;
/// How long after its first frame the app is at rest: its start's work is over well before.
const REST: Duration = Duration::from_secs(3);

/// One start's numbers, in the order of [`MEASURES`].
type Start = [f64; 5];
const MEASURES: [&str; 5] = [
    "first frame handed over, ms",
    "first frame presented, ms",
    "resident at rest, MiB",
    "of it private, MiB",
    "proportional at rest, MiB",
];

/// The first frame as the program's log shows it.
struct Commit {
    /// Ms since the program's start.
    at: f64,
    /// The log's own time of the commit, in ms.
    stamp: f64,
    /// The callback the commit asks for, as `wl_callback#<id>`.
    callback: String,
}

/// The time in front of a log's line, in ms; `None` for a line that is no message.
fn stamp(line: &str) -> Option<f64> {
    let (stamp, _) = line.strip_prefix('[')?.split_once(']')?;
    stamp.trim().parse().ok()
}

/// The last lines read, each cut before its arguments, which can hold text.
#[derive(Default)]
struct Tail(VecDeque<String>);

impl Tail {
    fn push(&mut self, line: &str) {
        if stamp(line).is_some() {
            let message = line.split('(').next().unwrap_or("");
            self.0.push_back(message.to_owned());
        }
        if self.0.len() > SHOWN {
            self.0.pop_front();
        }
    }

    fn fail(&self, why: &str) -> ! {
        panic!("{why}; the last messages: {:#?}", self.0)
    }
}

/// Waits for the first commit with a buffer in `lines`, each with its ms since the start.
fn first_commit(lines: &Receiver<(f64, String)>) -> Commit {
    let end = Instant::now() + MAX_WAIT;
    let mut tail = Tail::default();
    let (mut callback, mut has_buffer) = (None, false);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let Ok((at, line)) = lines.recv_timeout(left) else {
            tail.fail("no first frame")
        };
        tail.push(&line);
        if !line.contains("wl_surface#") {
            continue;
        }
        if let Some((_, rest)) = line.split_once(".frame(new id ") {
            callback = Some(rest.trim_end_matches(')').to_owned());
        } else if line.contains(".attach(wl_buffer#") {
            has_buffer = true;
        } else if line.contains(".commit()") && has_buffer {
            let Some(callback) = callback else {
                tail.fail("the first frame asks for no callback")
            };
            let stamp = stamp(&line).expect("a message has its time");
            return Commit {
                at,
                stamp,
                callback,
            };
        }
    }
}

/// Waits until the compositor's log from byte `from` on shows its answer to `commit`; the ms between
/// the two.
fn answered_after(log: &str, from: usize, commit: &Commit) -> f64 {
    let end = Instant::now() + MAX_WAIT;
    let done = format!("{}.done(", commit.callback);
    loop {
        let bytes = std::fs::read(log).expect("the compositor's log");
        let text = String::from_utf8_lossy(&bytes[from..]);
        let answer = text
            .lines()
            .filter(|line| line.contains(&done))
            .filter_map(stamp)
            .find(|&at| at >= commit.stamp);
        if let Some(at) = answer {
            return at - commit.stamp;
        }
        if Instant::now() > end {
            let mut tail = Tail::default();
            text.lines().for_each(|line| tail.push(line));
            tail.fail("the compositor did not answer the first frame");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// One start of `program`, and whether it loaded libcurl.
fn start(program: &str, log: &str) -> (Start, bool) {
    let logged = std::fs::metadata(log).expect("the compositor's log").len();
    let begun = Instant::now();
    let child = Command::new(program)
        .env("WAYLAND_DEBUG", "client")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the gallery starts");
    let mut program = Program(child);
    let output = program.0.stderr.take().expect("piped above");
    let (line_to, lines) = mpsc::channel();
    // It reads to the end, or the program waits for room in the pipe.
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            let _ = line_to.send((begun.elapsed().as_secs_f64() * 1e3, line));
        }
    });
    let commit = first_commit(&lines);
    let from = usize::try_from(logged).expect("a log's length");
    let answered = answered_after(log, from, &commit);
    thread::sleep(REST);
    let pid = program.0.id().to_string();
    let mib = |file: &str, field: &str| kib(&pid, file, field) as f64 / 1024.0;
    let numbers = [
        commit.at,
        commit.at + answered,
        mib("status", "VmRSS"),
        mib("status", "RssAnon"),
        mib("smaps_rollup", "Pss"),
    ];
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).expect("its libraries");
    let has_library = maps.contains("libcurl");
    (numbers, has_library)
}

#[test]
#[ignore = "a measurement: needs two built galleries, a Wayland compositor and an idle machine"]
fn gallery_start() {
    let programs = ["FRAMEBIND_GALLERY_HTTPS", "FRAMEBIND_GALLERY_PLAIN"]
        .map(|name| env::var(name).unwrap_or_else(|_| panic!("{name} names a built gallery")));
    let log = env::var("FRAMEBIND_COMPOSITOR_LOG").expect("it names the compositor's log");
    let starts = env::var(COUNT).map_or(STARTS, |count| count.parse().expect("a number"));
    let mut runs: [Vec<Start>; 2] = [Vec::new(), Vec::new()];
    println!("load before {}", load().trim());
    for turn in 0..WARM_UP + starts {
        let mut order = [0, 1];
        if turn % 2 == 1 {
            order.reverse();
        }
        for at in order {
            let (numbers, has_library) = start(&programs[at], &log);
            assert_eq!(has_library, at == 0, "only the half loads libcurl");
            if turn >= WARM_UP {
                runs[at].push(numbers);
            }
        }
    }
    println!("load after {}", load().trim());
    for (at, measure) in MEASURES.iter().enumerate() {
        let [with, without] =
            [0, 1].map(|side| runs[side].iter().map(|run| run[at]).collect::<Vec<_>>());
        row(measure, "with the half", with.iter().copied());
        row(measure, "without", without.iter().copied());
        verdict(measure, &with, &without);
    }
}
