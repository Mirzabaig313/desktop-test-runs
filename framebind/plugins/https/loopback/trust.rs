//! Puts a test server's certificate among Windows' trusted roots for the time of the test, with the
//! system's own `certutil`.
//!
//! By default it goes into the current user's store, and Windows can ask the person at the screen
//! to confirm each add and each removal. With `FRAMEBIND_LOOPBACK_ROOTS` set to `machine` it goes
//! into the machine's store, which needs an administrator. Use that on a throwaway machine only.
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

/// Includes a person's answer. `certutil` is stopped after it.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// The most certificates of earlier runs that are removed.
const MAX_LEFTOVERS: usize = 100;

/// One certificate among the trusted roots, removed when this drops, also after a failed test.
pub struct Trusted {
    /// The certificate's SHA-1 hash, which names it in the store.
    thumbprint: String,
}

impl Trusted {
    /// Removes every certificate that an earlier run left, then adds the DER certificate `file`.
    #[cfg_attr(
        not(framebind_lab),
        expect(dead_code, reason = "without the flag no case trusts a certificate")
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
        // Made before the add, so that an add that fails half way is undone too.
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
        // Also printed beside the test's own failure.
        eprintln!("{warning}");
        assert!(thread::panicking(), "{warning}");
    }
}

/// Tells the person who runs the tests what to do.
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
