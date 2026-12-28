//! The test-only trust, behind `cfg(framebind_lab)`. For one host and port the server's trust is
//! evaluated with one given certificate as its only root, and the host-name check stays. The
//! system's trust store is never changed.
//!
//! `objc2-foundation` binds neither `serverTrust` nor the Security calls, so they are declared
//! here.

use std::ffi::c_void;
use std::fmt;
use std::ptr;

use framebind_plugin_https::platform::AllowedHosts;
use objc2::encode::{Encoding, RefEncode};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, msg_send};
use objc2_foundation::{
    NSArray, NSData, NSURLCredential, NSURLProtectionSpace, NSURLSessionAuthChallengeDisposition,
};

const SEC_SUCCESS: i32 = 0;

/// The Security framework's trust object (`SecTrustRef` points at one), opaque.
#[repr(C)]
struct SecTrust {
    _opaque: [u8; 0],
}

// SAFETY: `SecTrustRef` is `struct __SecTrust *`, whose Objective-C encoding is `^{__SecTrust=}`: a
// pointer to this struct encodes as that.
unsafe impl RefEncode for SecTrust {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__SecTrust", &[]));
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    /// Returns a certificate from DER data, which the caller releases, or null.
    fn SecCertificateCreateWithData(allocator: *const c_void, data: *const c_void) -> *mut c_void;
    /// Sets the roots the evaluation of `trust` uses.
    fn SecTrustSetAnchorCertificates(trust: *mut SecTrust, anchors: *const c_void) -> i32;
    /// With true, the evaluation uses those roots alone.
    fn SecTrustSetAnchorCertificatesOnly(trust: *mut SecTrust, only: u8) -> i32;
    /// Whether `trust` is trusted. The error is optional.
    fn SecTrustEvaluateWithError(trust: *mut SecTrust, error: *mut *mut c_void) -> bool;
}

/// One server and the certificate the half trusts for it. `Debug` shows neither.
pub(crate) struct LabAnchor {
    /// `None` for a `host_port` outside the allowed hosts' grammar, as no request reaches such a
    /// server.
    server: Option<AllowedHosts>,
    der: &'static [u8],
}

impl LabAnchor {
    /// `host_port` is `host` or `host:port`, port 443 when none is named.
    pub(crate) fn new(host_port: &str, der: &'static [u8]) -> LabAnchor {
        LabAnchor {
            server: AllowedHosts::new(&[host_port]).ok(),
            der,
        }
    }

    /// The answer to a server-trust challenge in `space`: `UseCredential` when it is for this
    /// anchor's server and the trust evaluates with the anchor as its only root, else the system's
    /// handling.
    ///
    /// For a server whose trust does not evaluate, the system's handling refuses the certificate in
    /// the tests. Whether it evaluates the trust with the anchor set here or with the system's
    /// roots is not known.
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
        let names = u32::try_from(space.port())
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

    pub(crate) fn names(&self, host: &str, port: u32) -> bool {
        self.server
            .as_ref()
            .is_some_and(|server| server.allows(host, port))
    }

    /// `None` when the space has no trust, the anchor does not read, the evaluation fails or the
    /// platform gives no credential.
    fn credential(&self, space: &NSURLProtectionSpace) -> Option<Retained<NSURLCredential>> {
        // SAFETY: `serverTrust` takes nothing and returns null or a `SecTrustRef` that the space
        // owns. `space` outlives every use below.
        let trust: *mut SecTrust = unsafe { msg_send![space, serverTrust] };
        if trust.is_null() {
            return None;
        }
        let anchors = self.anchors()?;
        // SAFETY: `trust` is the space's live trust object, and `anchors` an array of one
        // certificate, which the calls retain as they need. `NSArray` is toll-free bridged to
        // `CFArray`. A null error pointer is allowed.
        let trusted = unsafe {
            SecTrustSetAnchorCertificates(trust, Retained::as_ptr(&anchors).cast()) == SEC_SUCCESS
                && SecTrustSetAnchorCertificatesOnly(trust, 1) == SEC_SUCCESS
                && SecTrustEvaluateWithError(trust, ptr::null_mut())
        };
        if !trusted {
            return None;
        }
        // SAFETY: `credentialForTrust:` takes a `SecTrustRef`, the live one above, and returns an
        // autoreleased credential or nil, which `msg_send!` retains.
        unsafe { msg_send![NSURLCredential::class(), credentialForTrust: trust] }
    }

    /// An array of one certificate, or `None` when the bytes do not read as one.
    fn anchors(&self) -> Option<Retained<NSArray<AnyObject>>> {
        let data = NSData::with_bytes(self.der);
        // SAFETY: the data is a live `NSData`, toll-free bridged to `CFData`, and a null allocator
        // is the default one. The certificate comes back retained once, or null.
        let certificate =
            unsafe { SecCertificateCreateWithData(ptr::null(), Retained::as_ptr(&data).cast()) };
        // SAFETY: a non-null `SecCertificateRef` is an Objective-C object on Apple systems,
        // retained once by its create call. `Retained` takes over that one reference.
        let certificate = unsafe { Retained::from_raw(certificate.cast::<AnyObject>()) }?;
        Some(NSArray::from_retained_slice(&[certificate]))
    }
}

impl fmt::Debug for LabAnchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LabAnchor")
            .field("names_a_server", &self.server.is_some())
            .field("der_len", &self.der.len())
            .finish()
    }
}
