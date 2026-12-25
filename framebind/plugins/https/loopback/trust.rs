//! Windows only: a test server's certificate among the trusted roots for the time of the test,
//! put there and taken away with the system's own `certutil`.
//!
//! By default it goes into the current user's store, and Windows can ask the person at the screen
//! to confirm each add and each removal. On a machine with nobody at it, `FRAMEBIND_LOOPBACK_ROOTS`
//! set to `machine` puts it into the machine's store in place of the user's, which needs an
//! administrator: for a throwaway machine only.
//!
//! The certificate names one host under `localhost`, signs nothing (`CA:FALSE`) and ends after a
//! day. Its key is deleted as soon as the server has read it.

use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::server::ROOT_NAME;

/// Chooses the store.
const ROOTS: &str = "FRAMEBIND_LOOPBACK_ROOTS";

/// How long `certutil` can take, a person's answer included; it is stopped after.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// The most certificates of earlier runs that are taken away.
const MAX_LEFTOVERS: usize = 100;

/// One certificate among the trusted roots, taken away when this drops, on a failed test too.
pub struct Trusted {
    /// The certificate's SHA-1 hash, which names it in the store.
    thumbprint: String,
}

impl Trusted {
    /// Takes away every certificate that an earlier run left, then puts the DER certificate `file`
    /// among the trusted roots.
    #[cfg_attr(
        not(feature = "lab-anchor"),
        expect(dead_code, reason = "without the feature no case trusts a certificate")
    )]
    pub fn new(file: &Path) -> Trusted {
        for _ in 0..MAX_LEFTOVERS {
            if certutil(&["-store", "Root", ROOT_NAME]).is_err() {
                break;
            }
            if let Err(why) = certutil(&["-delstore", "Root", ROOT_NAME]) {
                panic!("{}", still_trusted(&why));
            }
        }
        let output = Command::new("openssl")
            .args(["x509", "-inform", "DER", "-noout", "-fingerprint", "-sha1"])
            .arg("-in")
            .arg(file)
            .output()
            .expect("openssl runs");
        let text = String::from_utf8_lossy(&output.stdout);
        let thumbprint = text.trim().rsplit('=').next().unwrap_or("");
        let thumbprint = thumbprint.replace(':', "");
        assert_eq!(thumbprint.len(), 40, "a SHA-1 hash: {text}");
        // Made before the add, so an add that fails half way is taken back too.
        let trusted = Trusted { thumbprint };
        let file = file.to_str().expect("UTF-8");
        if let Err(why) = certutil(&["-f", "-addstore", "Root", file]) {
            panic!("the test's certificate was not added: {why}");
        }
        trusted
    }
}

impl Drop for Trusted {
    fn drop(&mut self) {
        let Err(why) = certutil(&["-delstore", "Root", &self.thumbprint]) else {
            return;
        };
        let warning = still_trusted(&why);
        // Beside the test's own failure too, whose output is then the one place that says so.
        eprintln!("{warning}");
        assert!(thread::panicking(), "{warning}");
    }
}

/// What the person who runs the tests has to know and do.
fn still_trusted(why: &str) -> String {
    let user = if is_machine() { "" } else { " -user" };
    format!(
        "WARNING: this computer STILL TRUSTS a test's root certificate ({why}). Remove it with: \
         certutil{user} -delstore Root {ROOT_NAME}"
    )
}

fn is_machine() -> bool {
    std::env::var_os(ROOTS).is_some_and(|roots| roots == "machine")
}

/// Runs `certutil` on the chosen store, for [`MAX_WAIT`] at most.
fn certutil(args: &[&str]) -> Result<(), String> {
    let mut command = Command::new("certutil");
    if !is_machine() {
        command.arg("-user");
    }
    command.args(args).stdin(Stdio::null());
    let started = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let mut child = started.map_err(|error| format!("certutil did not start: {error}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("certutil {}: {status}", args[0])),
            Ok(None) if start.elapsed() < MAX_WAIT => thread::sleep(Duration::from_millis(20)),
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("certutil {} was stopped, unanswered", args[0]));
            }
        }
    }
}
