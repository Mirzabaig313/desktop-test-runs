//! Signs a release for `--sign`: the program on Windows with `signtool`, the archive on Linux with
//! `gpg`.
//!
//! The name of the certificate or the key goes to these tools and is never printed: `-v` shows a
//! placeholder, and since the tools repeat the name, their output is dropped. The tool never reads
//! a key, a password or a certificate. The keys stay in Windows' certificate store and in GnuPG,
//! which ask for a password themselves.

use std::path::{Path, PathBuf};

use super::route::{DesktopApp, Request};
use crate::exit::Failure;
use crate::system::{Captured, Invocation, announce};
use crate::tools::windows::{self, Lookup, Processor, Registry};
use crate::tools::{self, own_folder};

/// Printed in place of the name.
const NAME_PLACEHOLDER: &str = "<identity>";

/// The server of Microsoft's guide. `windows.timestamp` names another one.
///
/// It is `http`. The server gets a hash, never the program. An answer that was changed on the way can
/// at most spoil the timestamp, since the program's own signature does not depend on it.
const TIMESTAMP_SERVER: &str = "http://timestamp.digicert.com";

/// A SHA-1 hash in hex digits, by which Windows names a certificate.
const THUMBPRINT_DIGITS: usize = 40;

/// `signtool.exe` and what a signature needs.
pub(super) struct SignTool<'a> {
    request: &'a Request<'a>,
    program: PathBuf,
    name: &'a str,
    timestamp: String,
}

impl<'a> SignTool<'a> {
    /// `None` without `--sign`.
    pub(super) fn find(
        request: &'a Request<'a>,
        app: &DesktopApp,
        processor: Processor,
    ) -> Result<Option<Self>, Failure> {
        let Some(name) = &request.options.sign else {
            return Ok(None);
        };
        let system = request.system;
        let run = |program: &Path, words: &[&str]| {
            let invocation = Invocation::new(program, &app.folder).args(words.iter().copied());
            announce(&invocation, request.verbose);
            system.run(&invocation).ok()
        };
        let found = Registry::open(system, &run)
            .map(|registry| windows::signtool(system, &registry, processor));
        let program = match found {
            Ok(Lookup::Found(program)) => program,
            Ok(Lookup::Missing) => {
                return Err(Failure::setup(
                    "signtool.exe is not in the Windows SDK of this PC, and --sign needs it; install \
                     the SDK's part \"Windows SDK Signing Tools for Desktop Apps\"",
                ));
            }
            Ok(Lookup::Unread(_)) | Err(_) => {
                return Err(Failure::setup(
                    "the Windows SDK's folder cannot be read from the registry, and --sign needs its \
                     signtool.exe; framebind doctor says more",
                ));
            }
        };
        let timestamp = app.settings.timestamp.as_deref();
        Ok(Some(Self {
            request,
            program,
            name,
            timestamp: timestamp.unwrap_or(TIMESTAMP_SERVER).to_owned(),
        }))
    }

    /// Signs the program and checks the signature as Windows does.
    pub(super) fn sign(&self, program: &Path) -> Result<(), Failure> {
        self.request.say(&format!(
            "timestamp: {} gets a hash, never the program",
            self.timestamp
        ))?;
        announce(
            &self.sign_invocation(NAME_PLACEHOLDER, program),
            self.request.verbose,
        );
        if !self.succeeds(&self.sign_invocation(self.name, program)) {
            return Err(Failure::step_failed(
                "signtool could not sign the program; its output is not kept, because it names the \
                 certificate. Check that one valid code signing certificate with its key in your \
                 certificate store (certmgr.msc, Personal) fits --sign: when more than one does, give \
                 the thumbprint, 40 hex digits. Check too that this PC reaches the timestamp server",
            ));
        }
        let verify = self.invocation().args(["verify", "/pa"]).arg(program);
        announce(&verify, self.request.verbose);
        if !self.succeeds(&verify) {
            return Err(Failure::step_failed(
                "signtool verify refused the signature: this computer does not trust the certificate. \
                 Its output is not kept, because it names the certificate. No new archive was made; \
                 use a certificate from an authority Windows trusts",
            ));
        }
        self.request.say("ok signature")
    }

    /// No `/a`, which would choose among several certificates that fit.
    fn sign_invocation(&self, name: &str, program: &Path) -> Invocation {
        let by = if is_thumbprint(self.name) {
            "/sha1"
        } else {
            "/n"
        };
        self.invocation()
            .args(["sign", "/s", "My", by, name, "/fd", "SHA256"])
            .args(["/tr", &self.timestamp, "/td", "SHA256"])
            .arg(program)
    }

    /// Runs in the SDK's folder, so no file of the app's folder is looked at.
    fn invocation(&self) -> Invocation {
        Invocation::new(&self.program, own_folder(&self.program))
    }

    /// Drops the output.
    fn succeeds(&self, invocation: &Invocation) -> bool {
        let captured = self.request.system.run(invocation);
        captured.is_ok_and(|captured| captured.status.succeeded())
    }
}

fn is_thumbprint(name: &str) -> bool {
    name.len() == THUMBPRINT_DIGITS && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The lengths of a fingerprint in hex digits: of a version 4 key and of a newer one.
const FINGERPRINT_DIGITS: [usize; 2] = [40, 64];

/// GnuPG and the key.
pub(super) struct Gpg<'a> {
    request: &'a Request<'a>,
    program: PathBuf,
    /// The one key that fits `--sign`. The name itself is never given to sign with: `gpg` takes the
    /// first key whose user id holds it, so `bob@example.com` would sign as `notbob@example.com`.
    fingerprint: String,
}

impl<'a> Gpg<'a> {
    /// `None` without `--sign`.
    pub(super) fn find(
        request: &'a Request<'a>,
        app: &DesktopApp,
    ) -> Result<Option<Self>, Failure> {
        let Some(name) = &request.options.sign else {
            return Ok(None);
        };
        let program = tools::gpg(request.system).ok_or_else(|| {
            Failure::setup(
                "gpg is not on PATH, and --sign signs with it; install GnuPG (the package gnupg)",
            )
        })?;
        let list = |query: &str| {
            Invocation::new(&program, &app.folder)
                .without_input()
                .args(["--batch", "--with-colons", "--list-secret-keys", query])
        };
        announce(&list(NAME_PLACEHOLDER), request.verbose);
        let captured = request.system.run(&list(&key_query(name)));
        let keys = captured.ok().and_then(|captured| usable_keys(&captured));
        let fingerprint = match keys.as_deref() {
            Some([one]) => one.clone(),
            Some([]) => {
                return Err(Failure::setup(
                    "no key of yours that can sign fits --sign; check that gpg --list-secret-keys \
                     lists one that has not expired. An address must be the key's whole address",
                ));
            }
            Some(_) => {
                return Err(Failure::setup(
                    "more than one of your keys fits --sign; give the key's fingerprint",
                ));
            }
            None => {
                return Err(Failure::setup(
                    "gpg's list of your keys cannot be read, so nothing is signed; check that gpg \
                     --list-secret-keys works",
                ));
            }
        };
        Ok(Some(Self {
            request,
            program,
            fingerprint,
        }))
    }

    /// Writes the signature of `file` as `signature`, both in `folder`, and checks it.
    pub(super) fn sign(&self, folder: &Path, file: &str, signature: &str) -> Result<(), Failure> {
        let sign = |key: &str| {
            self.invocation(folder)
                .args(["--armor", "--detach-sign", "--local-user", key])
                .args(["--output", signature, file])
        };
        announce(&sign(NAME_PLACEHOLDER), self.request.verbose);
        // Standard input stays, since `gpg` finds by it the terminal to ask for a passphrase on.
        if !self.succeeds(&sign(&self.fingerprint)) {
            return Err(Failure::step_failed(
                "gpg could not sign the archive; its output is not kept, because it names the key. \
                 Check that the key's secret part is on this machine or its card is in, and that its \
                 passphrase was given",
            ));
        }
        let verify = self
            .invocation(folder)
            .without_input()
            .args(["--verify", signature, file]);
        announce(&verify, self.request.verbose);
        if !self.succeeds(&verify) {
            return Err(Failure::step_failed(
                "gpg --verify refused the new signature; its output is not kept, because it names the \
                 key. No new archive was made",
            ));
        }
        self.request.say("ok signature")
    }

    fn invocation(&self, folder: &Path) -> Invocation {
        Invocation::new(&self.program, folder).without_output()
    }

    fn succeeds(&self, invocation: &Invocation) -> bool {
        let status = self.request.system.stream(invocation);
        status.is_ok_and(|status| status.succeeded())
    }
}

/// How `gpg` is asked for `name`. It matches an address in angle brackets and a fingerprint exactly,
/// and anything else as a part of a user id.
fn key_query(name: &str) -> String {
    let digits: String = name.chars().filter(|&letter| letter != ' ').collect();
    let digits = digits.strip_prefix("0x").unwrap_or(&digits);
    if is_fingerprint(digits) {
        return digits.to_owned();
    }
    let is_address = name.matches('@').count() == 1
        && !name.contains(|letter: char| letter.is_whitespace() || letter == '<');
    if is_address {
        format!("<{name}>")
    } else {
        name.to_owned()
    }
}

fn is_fingerprint(text: &str) -> bool {
    FINGERPRINT_DIGITS.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The fingerprints of the keys that can sign, out of `gpg --with-colons` (GnuPG's `doc/DETAILS`).
/// `None` for an answer that cannot be read.
fn usable_keys(captured: &Captured) -> Option<Vec<String>> {
    let mut usable = Vec::new();
    let mut any = false;
    // Whether the key can sign, between its `sec` line and its own `fpr` line.
    let mut open: Option<bool> = None;
    for line in captured.output_lines() {
        let fields: Vec<&str> = line.split(':').collect();
        match (fields[0], open) {
            ("sec", None) => {
                any = true;
                open = Some(can_sign(fields.get(1)?, fields.get(11)?)?);
            }
            ("sec" | "ssb", Some(_)) => return None,
            ("fpr", Some(counts)) => {
                let fingerprint = fields.get(9).filter(|text| is_fingerprint(text))?;
                if counts {
                    usable.push((*fingerprint).to_owned());
                }
                open = None;
            }
            _ => {}
        }
    }
    // `gpg` also fails when no key fits, and then lists none.
    let is_whole = open.is_none() && (captured.status.succeeded() || !any);
    is_whole.then_some(usable)
}

/// `None` for a validity that `gpg` does not document. Capital letters are what the whole key can
/// do, its subkeys counted: `S` signs, `D` is disabled.
fn can_sign(validity: &str, capabilities: &str) -> Option<bool> {
    match validity {
        "i" | "d" | "r" | "e" => Some(false),
        "o" | "-" | "q" | "n" | "m" | "f" | "u" | "w" | "s" => {
            Some(capabilities.contains('S') && !capabilities.contains('D'))
        }
        _ => None,
    }
}
