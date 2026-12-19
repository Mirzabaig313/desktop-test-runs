//! The loopback server of one test: a throwaway certificate made with `openssl` in a temporary
//! folder of its own (design 4.6's recipe), and Bun's TLS server on 127.0.0.1 with it. The
//! folder, the certificate and its key are deleted, and the server stopped, when the `Server`
//! drops, on a failed test too.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use super::LONG;

/// The server's script, written to the run's folder so Bun reads no configuration of the
/// repository's.
const SCRIPT: &str = include_str!("server.ts");

/// Folders made by this process, so two tests at once get two.
static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A temporary folder, deleted with everything in it when it drops.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Folder {
        let n = FOLDERS.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "framebind-https-loopback-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("a temporary folder");
        Folder(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A throwaway certificate for `localhost` and its key, in `folder`: `<name>.pem`,
/// `<name>.key` and the DER form `<name>.der`, which it returns.
pub fn certificate(folder: &Folder, name: &str) -> Vec<u8> {
    let pem = folder.path().join(format!("{name}.pem"));
    let key = folder.path().join(format!("{name}.key"));
    let der = folder.path().join(format!("{name}.der"));
    run(Command::new("openssl")
        .args(["req", "-x509", "-newkey", "ec", "-pkeyopt"])
        .arg("ec_paramgen_curve:prime256v1")
        .args(["-noenc", "-days", "1", "-subj", "/CN=localhost"])
        .args(["-addext", "subjectAltName=DNS:localhost"])
        .args(["-addext", "basicConstraints=critical,CA:FALSE"])
        .args(["-addext", "extendedKeyUsage=serverAuth"])
        .args(["-addext", "keyUsage=critical,digitalSignature"])
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&pem));
    run(Command::new("openssl")
        .args(["x509", "-outform", "DER", "-in"])
        .arg(&pem)
        .arg("-out")
        .arg(&der));
    fs::read(&der).expect("the DER certificate")
}

fn run(command: &mut Command) {
    let output = command.stdin(Stdio::null()).output().expect("openssl runs");
    assert!(output.status.success(), "openssl failed: {output:?}");
}

/// Bun's TLS server for the run, with the certificate `cert` made in its folder.
pub struct Server {
    child: Child,
    lines: Receiver<String>,
    pub port: u16,
    pub der: Vec<u8>,
    // Dropped after the child is stopped: the field order is the drop order.
    _folder: Folder,
}

impl Server {
    pub fn start() -> Server {
        let folder = Folder::new();
        let der = certificate(&folder, "server");
        let script = folder.path().join("server.ts");
        fs::write(&script, SCRIPT).expect("the server script");
        let mut child = Command::new("bun")
            .arg(&script)
            .arg(folder.path().join("server.pem"))
            .arg(folder.path().join("server.key"))
            .current_dir(folder.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("bun runs");
        let stdout = child.stdout.take().expect("piped above");
        let (send, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        let mut server = Server {
            child,
            lines,
            port: 0,
            der,
            _folder: folder,
        };
        let line = server.next_line();
        server.port = line
            .strip_prefix("port=")
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("the server's first line names its port: {line:?}"));
        server
    }

    /// The server's next line on its standard output.
    pub fn next_line(&self) -> String {
        self.lines
            .recv_timeout(LONG)
            .expect("a line from the server")
    }

    /// The allowed-host entry of the server: `localhost:<port>`.
    pub fn host_port(&self) -> String {
        format!("localhost:{}", self.port)
    }

    /// The certificate as the `'static` bytes `with_lab_anchor` takes: leaked, a test's few
    /// hundred bytes.
    #[cfg(feature = "lab-anchor")]
    pub fn anchor(&self) -> &'static [u8] {
        Vec::leak(self.der.clone())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
