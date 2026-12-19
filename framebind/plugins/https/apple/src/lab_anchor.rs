//! The test-only trust (design 4.6), behind the feature `lab-anchor`: for one host and port the
//! server's trust is evaluated with one given certificate as its only root, the host-name check
//! kept; every other server gets the system's evaluation. The system's trust store is never
//! changed.
//!
//! `objc2-foundation` binds neither `serverTrust` nor the Security calls, so this module
//! declares the four Security functions it calls and sends `serverTrust` and
//! `credentialForTrust:` itself.

use std::ffi::c_void;
use std::fmt;
use std::ptr;

use objc2::encode::{Encoding, RefEncode};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, msg_send};
use objc2_foundation::{
    NSArray, NSData, NSURLCredential, NSURLProtectionSpace, NSURLSessionAuthChallengeDisposition,
};

/// The port of a host the anchor names with no port.
const HTTPS_PORT: u16 = 443;

/// `errSecSuccess`.
const SEC_SUCCESS: i32 = 0;

/// The Security framework's trust object (`SecTrustRef` points at one), opaque.
#[repr(C)]
struct SecTrust {
    _opaque: [u8; 0],
}

// SAFETY: `SecTrustRef` is `struct __SecTrust *`, whose Objective-C encoding is
// `^{__SecTrust=}`: a pointer to this struct encodes as that.
unsafe impl RefEncode for SecTrust {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__SecTrust", &[]));
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    /// `SecCertificateCreateWithData`: a certificate (+1) from DER data, or null.
    fn SecCertificateCreateWithData(allocator: *const c_void, data: *const c_void) -> *mut c_void;
    /// `SecTrustSetAnchorCertificates`: the roots the evaluation of `trust` uses.
    fn SecTrustSetAnchorCertificates(trust: *mut SecTrust, anchors: *const c_void) -> i32;
    /// `SecTrustSetAnchorCertificatesOnly`: with true, those roots alone.
    fn SecTrustSetAnchorCertificatesOnly(trust: *mut SecTrust, only: u8) -> i32;
    /// `SecTrustEvaluateWithError`: whether `trust` is trusted; the error is optional.
    fn SecTrustEvaluateWithError(trust: *mut SecTrust, error: *mut *mut c_void) -> bool;
}

/// One server and the certificate the half trusts for it. `Debug` shows the port only.
pub(crate) struct LabAnchor {
    /// The host and port, or `None` for a `host_port` that names none.
    server: Option<(String, u16)>,
    der: &'static [u8],
}

impl LabAnchor {
    /// The anchor `der` for `host_port`: `host` or `host:port`, port 443 when none is named.
    pub(crate) fn new(host_port: &str, der: &'static [u8]) -> LabAnchor {
        LabAnchor {
            server: server_of(host_port),
            der,
        }
    }

    /// The answer to a server-trust challenge in `space`: the system's handling for every other
    /// server, and for an anchor the system cannot read. For its server, `UseCredential` when
    /// the trust evaluates with the anchor as its only root; else the system's handling. The
    /// system then refuses the server's certificate (code 3 in the tests); whether its handling
    /// evaluates the trust with the anchor set here or with the system's roots is not known.
    pub(crate) fn answer(
        &self,
        space: &NSURLProtectionSpace,
    ) -> (
        NSURLSessionAuthChallengeDisposition,
        Option<Retained<NSURLCredential>>,
    ) {
        let default = (
            NSURLSessionAuthChallengeDisposition::PerformDefaultHandling,
            None,
        );
        let names = u16::try_from(space.port())
            .is_ok_and(|port| self.names(&space.host().to_string(), port));
        if !names {
            return default;
        }
        match self.credential(space) {
            Some(credential) => (
                NSURLSessionAuthChallengeDisposition::UseCredential,
                Some(credential),
            ),
            None => default,
        }
    }

    /// Whether the anchor is for the server `host` on `port`: both must match.
    pub(crate) fn names(&self, host: &str, port: u16) -> bool {
        self.server
            .as_ref()
            .is_some_and(|(anchored, anchored_port)| *anchored_port == port && anchored == host)
    }

    /// The credential for the server's trust in `space` when it evaluates with the anchor as
    /// its only root; `None` when the space has no trust, the anchor does not read, the
    /// evaluation fails or the platform gives no credential.
    fn credential(&self, space: &NSURLProtectionSpace) -> Option<Retained<NSURLCredential>> {
        // SAFETY: `serverTrust` takes nothing and returns a `SecTrustRef` the space owns (or
        // null), valid while `space` lives, which outlives every use below.
        let trust: *mut SecTrust = unsafe { msg_send![space, serverTrust] };
        if trust.is_null() {
            return None;
        }
        let anchors = self.anchors()?;
        // SAFETY: `trust` is the space's live trust object (above), and `anchors` an array of
        // one certificate, which the calls retain as they need; `NSArray` is toll-free bridged
        // to `CFArray`. The evaluation's error is not asked for (null is allowed).
        let trusted = unsafe {
            SecTrustSetAnchorCertificates(trust, Retained::as_ptr(&anchors).cast()) == SEC_SUCCESS
                && SecTrustSetAnchorCertificatesOnly(trust, 1) == SEC_SUCCESS
                && SecTrustEvaluateWithError(trust, ptr::null_mut())
        };
        if !trusted {
            return None;
        }
        // SAFETY: `credentialForTrust:` takes a `SecTrustRef`, the live one above, and returns
        // a credential, autoreleased, or nil; `msg_send!` retains a credential.
        unsafe { msg_send![NSURLCredential::class(), credentialForTrust: trust] }
    }

    /// The anchor as an array of one certificate, or `None` when the bytes do not read as one.
    fn anchors(&self) -> Option<Retained<NSArray<AnyObject>>> {
        let data = NSData::with_bytes(self.der);
        // SAFETY: the data is a live `NSData`, toll-free bridged to `CFData`, and a null
        // allocator is the default one. The certificate comes back retained once, or null.
        let certificate =
            unsafe { SecCertificateCreateWithData(ptr::null(), Retained::as_ptr(&data).cast()) };
        // SAFETY: a non-null `SecCertificateRef` is a Core Foundation object, which is an
        // Objective-C object on Apple systems, retained once by its create call above:
        // `Retained` takes over that one reference and releases it once.
        let certificate = unsafe { Retained::from_raw(certificate.cast::<AnyObject>()) }?;
        Some(NSArray::from_retained_slice(&[certificate]))
    }
}

/// The host and port `host_port` names: `host`, port 443, or `host:port`; `None` for an empty
/// host or a port that is not 1 to 65535.
fn server_of(host_port: &str) -> Option<(String, u16)> {
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok().filter(|&port| port != 0)?),
        None => (host_port, HTTPS_PORT),
    };
    (!host.is_empty()).then(|| (host.to_owned(), port))
}

impl fmt::Debug for LabAnchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LabAnchor")
            .field("port", &self.server.as_ref().map(|(_, port)| port))
            .field("der_len", &self.der.len())
            .finish()
    }
}
