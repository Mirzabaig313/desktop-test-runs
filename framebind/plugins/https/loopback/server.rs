//! The loopback server of one test: a throwaway certificate made with `openssl` in a temporary
//! folder of its own, and Bun's TLS server on 127.0.0.1 with it. The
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

/// The name of a test's certificate among Windows' trusted roots.
#[cfg(target_os = "windows")]
pub const ROOT_NAME: &str = "framebind-loopback-test";

/// The subject of every certificate made here. The name a client checks is the certificate's
/// alternative name. On Windows, where a test puts the certificate among the trusted roots, it says
/// whose it is.
const SUBJECT: &str = if cfg!(target_os = "windows") {
    "/CN=framebind-loopback-test"
} else {
    "/CN=localhost"
};

/// A throwaway certificate for `localhost` and its key, in `folder`: `<name>.pem`,
/// `<name>.key` and the DER form `<name>.der`, which it returns.
#[cfg(not(target_os = "windows"))]
pub fn certificate(folder: &Folder, name: &str) -> Vec<u8> {
    certificate_for(folder, name, "localhost")
}

/// The same for the server `host`.
fn certificate_for(folder: &Folder, name: &str, host: &str) -> Vec<u8> {
    let pem = folder.path().join(format!("{name}.pem"));
    let key = folder.path().join(format!("{name}.key"));
    let der = folder.path().join(format!("{name}.der"));
    run(Command::new("openssl")
        .args(["req", "-x509", "-newkey", "ec", "-pkeyopt"])
        .arg("ec_paramgen_curve:prime256v1")
        .args(["-noenc", "-days", "1", "-subj", SUBJECT])
        .args(["-addext", &format!("subjectAltName=DNS:{host}")])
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
    #[cfg(target_os = "windows")]
    trust: std::sync::OnceLock<super::trust::Trusted>,
    // Dropped after the child is stopped: the field order is the drop order.
    _folder: Folder,
}

impl Server {
    /// The server of `server.ts`.
    pub fn start() -> Server {
        Server::run("serve", &[])
    }

    /// The server of `server.ts` in `mode`, with `args` after its own.
    pub fn run(mode: &str, args: &[&str]) -> Server {
        Server::run_named(mode, args, "localhost")
    }

    /// The same server with a certificate for `host`.
    pub fn run_named(mode: &str, args: &[&str], host: &str) -> Server {
        Server::run_script(SCRIPT, mode, args, host)
    }

    /// The server of `source`, a script that starts as `server.ts` does: with the certificate's
    /// file, the key's, `mode` and `args`, and a first line that names its port.
    pub fn run_script(source: &str, mode: &str, args: &[&str], host: &str) -> Server {
        let folder = Folder::new();
        let der = certificate_for(&folder, "server", host);
        let script = folder.path().join("server.ts");
        fs::write(&script, source).expect("the server script");
        let mut child = Command::new("bun")
            .arg(&script)
            .arg(folder.path().join("server.pem"))
            .arg(folder.path().join("server.key"))
            .arg(mode)
            .args(args)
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
            #[cfg(target_os = "windows")]
            trust: std::sync::OnceLock::new(),
            _folder: folder,
        };
        let line = server.next_line();
        server.port = line
            .strip_prefix("port=")
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("the server's first line names its port: {line:?}"));
        // The server has read it. A test process that is killed leaves its folder, and with it the
        // certificate, which some system may trust; never the key.
        fs::remove_file(server._folder.path().join("server.key")).expect("the key is deleted");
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

    /// Puts the certificate among the trusted roots until this drops.
    #[cfg(all(target_os = "windows", framebind_lab))]
    pub fn trust(&self) {
        self.trust
            .get_or_init(|| super::trust::Trusted::new(&self._folder.path().join("server.der")));
    }

    /// The certificate as the `'static` bytes `with_lab_anchor` takes: leaked, a test's few
    /// hundred bytes.
    #[cfg(framebind_lab)]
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
