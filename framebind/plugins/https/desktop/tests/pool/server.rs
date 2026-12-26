//! The probe's server process and its throwaway certificate, trusted for as long as the server lives.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const SCRIPT: &str = include_str!("server.ts");
const LONG: Duration = Duration::from_secs(20);

type Lines = Arc<Mutex<Vec<(Instant, String)>>>;

/// One request as the server saw it.
#[derive(Debug, Clone)]
pub struct Seen {
    /// When its line came here: after the server printed it, never before.
    pub at: Instant,
    pub is_whole: bool,
    pub connection: u32,
    /// Its place on the connection, from 0.
    pub index: u32,
    pub method: String,
}

pub struct Server {
    child: Child,
    stdin: ChildStdin,
    lines: Lines,
    /// The lines before this one were read.
    read: usize,
    marks: u32,
    folder: PathBuf,
    thumbprint: String,
}

fn run(command: &mut Command) -> Output {
    let output = command.stdin(Stdio::null()).output().expect("it starts");
    assert!(output.status.success(), "{command:?}: {output:?}");
    output
}

impl Server {
    pub fn start() -> Server {
        let folder = std::env::temp_dir().join(format!("framebind-pool-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a temporary folder");
        let file = |name: &str| folder.join(name);
        // Its own, since a copy of openssl in another folder finds none.
        std::fs::write(file("openssl.cnf"), "[req]\ndistinguished_name = dn\n[dn]\n")
            .expect("the configuration");
        run(Command::new("openssl")
            .args(["req", "-x509", "-config"])
            .arg(file("openssl.cnf"))
            .args(["-newkey", "ec", "-pkeyopt"])
            .args(["ec_paramgen_curve:prime256v1", "-noenc", "-days", "1"])
            .args(["-subj", "/CN=framebind-pool-probe"])
            .args(["-addext", "subjectAltName=DNS:localhost"])
            .args(["-addext", "basicConstraints=critical,CA:FALSE"])
            .args(["-addext", "extendedKeyUsage=serverAuth"])
            .args(["-addext", "keyUsage=critical,digitalSignature"])
            .arg("-keyout")
            .arg(file("key.pem"))
            .arg("-out")
            .arg(file("cert.pem")));
        let print = run(Command::new("openssl")
            .args(["x509", "-noout", "-fingerprint", "-sha1", "-in"])
            .arg(file("cert.pem")));
        let print = String::from_utf8_lossy(&print.stdout);
        let thumbprint = print.trim().rsplit('=').next().unwrap_or("").replace(':', "");
        assert_eq!(thumbprint.len(), 40, "{print}");
        run(Command::new("certutil")
            .args(["-f", "-addstore", "Root"])
            .arg(file("cert.pem")));
        std::fs::write(file("server.ts"), SCRIPT).expect("the script");
        let mut child = Command::new("bun")
            .arg(file("server.ts"))
            .arg(file("cert.pem"))
            .arg(file("key.pem"))
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("bun runs");
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let lines = Lines::default();
        let into = Arc::clone(&lines);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                into.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((Instant::now(), line));
            }
        });
        Server {
            child,
            stdin,
            lines,
            read: 0,
            marks: 0,
            folder,
            thumbprint,
        }
    }

    pub fn certificate(&self) -> PathBuf {
        self.folder.join("cert.pem")
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn tell(&mut self, command: &str) {
        writeln!(self.stdin, "{command}").expect("the server reads");
        self.stdin.flush().expect("the server reads");
    }

    /// Every line since the last call, up to and with the first that starts with `end`.
    fn until(&mut self, end: &str) -> Vec<(Instant, String)> {
        let start = Instant::now();
        loop {
            {
                let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
                let new = &lines[self.read..];
                if let Some(at) = new.iter().position(|(_, line)| line.starts_with(end)) {
                    let taken = new[..=at].to_vec();
                    self.read += at + 1;
                    return taken;
                }
            }
            assert!(start.elapsed() < LONG, "the server never said {end:?}");
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// A port no connection was made to.
    pub fn new_port(&mut self) -> u16 {
        self.tell("new");
        let lines = self.until("port ");
        let port = lines.last().and_then(|(_, line)| line[5..].trim().parse().ok());
        port.expect("a port")
    }

    /// Closes every connection as `how` says and waits until they are closed there.
    pub fn close_all(&mut self, how: &str) {
        self.tell(how);
        self.until("done");
    }

    /// The requests since the last look, with those that were on their way.
    pub fn seen(&mut self) -> Vec<Seen> {
        std::thread::sleep(Duration::from_millis(15));
        self.marks += 1;
        let mark = format!("mark {}", self.marks);
        self.tell(&mark);
        let lines = self.until(&mark);
        lines.iter().filter_map(|(at, line)| seen(*at, line)).collect()
    }
}

fn seen(at: Instant, line: &str) -> Option<Seen> {
    let mut words = line.split(' ');
    let is_whole = match words.next()? {
        "head" => false,
        "whole" => true,
        _ => return None,
    };
    Some(Seen {
        at,
        is_whole,
        connection: words.next()?.parse().ok()?,
        index: words.next()?.parse().ok()?,
        method: words.next()?.to_owned(),
    })
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let taken = Command::new("certutil")
            .args(["-delstore", "Root", &self.thumbprint])
            .stdout(Stdio::null())
            .status();
        if !taken.is_ok_and(|status| status.success()) {
            println!("WARNING: the certificate {} is still trusted", self.thumbprint);
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
