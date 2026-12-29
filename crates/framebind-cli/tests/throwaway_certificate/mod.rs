//! A code signing certificate for the time of one test, trusted by the machine for a part of it.
//!
//! `signtool` takes the certificate from the current user's store, and the trust goes into the
//! machine's store, where nobody is asked to confirm it. Both are removed when the values drop, also
//! after a failed test. The key cannot be exported and the certificate ends after a day.
//!
//! A test that is killed removes nothing: the certificate, its key and the trust stay. So this runs
//! only on machines that are thrown away afterwards ([`is_throwaway_machine`]).

use std::path::Path;
use std::process::Command;
use std::thread;

/// Unlike any other certificate's name.
pub const NAME: &str = "Framebind Throwaway Signer";

/// Set to `machine` on a machine that is thrown away after the tests, as for the HTTPS plugin's
/// loopback tests.
const ROOTS: &str = "FRAMEBIND_LOOPBACK_ROOTS";

pub fn is_throwaway_machine() -> bool {
    std::env::var_os(ROOTS).is_some_and(|roots| roots == "machine")
}

/// A certificate with its key in the current user's store.
pub struct Certificate {
    thumbprint: String,
}

impl Certificate {
    pub fn new() -> Self {
        let made = powershell(&format!(
            "(New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN={NAME}' \
             -KeyExportPolicy NonExportable -CertStoreLocation Cert:\\CurrentUser\\My \
             -NotAfter (Get-Date).AddDays(1)).Thumbprint"
        ));
        let thumbprint = made.expect("a certificate").trim().to_owned();
        assert_eq!(thumbprint.len(), 40, "a SHA-1 hash: {thumbprint}");
        Self { thumbprint }
    }

    pub fn thumbprint(&self) -> &str {
        &self.thumbprint
    }
}

impl Drop for Certificate {
    fn drop(&mut self) {
        let hash = &self.thumbprint;
        warn_unless_removed(
            powershell(&format!(
                "Remove-Item Cert:\\CurrentUser\\My\\{hash} -DeleteKey"
            )),
            "the current user's store My",
        );
    }
}

/// The certificate among the machine's trusted roots.
pub struct Trusted {
    thumbprint: String,
}

impl Trusted {
    /// Exports the certificate, without its key, into `folder`.
    pub fn new(certificate: &Certificate, folder: &Path) -> Self {
        let file = folder.join("throwaway.cer");
        let hash = certificate.thumbprint();
        powershell(&format!(
            "Export-Certificate -Cert Cert:\\CurrentUser\\My\\{hash} -FilePath '{}'",
            file.display()
        ))
        .expect("the certificate is written");
        // Made before the add, so that an add that fails half way is undone too.
        let trusted = Self {
            thumbprint: hash.to_owned(),
        };
        let file = file.to_str().expect("UTF-8");
        output_of(Command::new(CERTUTIL).args(["-f", "-addstore", "Root", file]))
            .expect("the certificate is trusted");
        trusted
    }
}

impl Drop for Trusted {
    fn drop(&mut self) {
        let mut remove = Command::new(CERTUTIL);
        remove.args(["-delstore", "Root", &self.thumbprint]);
        warn_unless_removed(output_of(&mut remove), "the machine's store Root");
    }
}

const CERTUTIL: &str = r"C:\Windows\System32\certutil.exe";
const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";

/// Without `PSModulePath`: a newer PowerShell above this process sets it to modules that Windows' own
/// cannot load.
fn powershell(script: &str) -> Result<String, String> {
    let script = format!("$ErrorActionPreference = 'Stop'; {script}");
    let mut command = Command::new(POWERSHELL);
    command
        .env_remove("PSModulePath")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    output_of(&mut command)
}

fn output_of(command: &mut Command) -> Result<String, String> {
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(format!("{}: {error}", output.status))
}

/// Printed beside the test's own failure too.
fn warn_unless_removed(removed: Result<String, String>, place: &str) {
    let Err(why) = removed else {
        return;
    };
    let warning = format!("WARNING: the certificate \"{NAME}\" is STILL in {place} ({why})");
    eprintln!("{warning}");
    assert!(thread::panicking(), "{warning}");
}
