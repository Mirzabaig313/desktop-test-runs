//! A response: what a reply that decodes carries, wiped when it drops.

use std::fmt;

use zeroize::Zeroizing;

/// One kept response header: the name as the request gave it, and the value the server sent,
/// if any, wiped on drop.
pub(crate) type KeptHeader = (String, Option<Zeroizing<String>>);

/// Any status, the kept headers and the body.
///
/// The kept header values and the body are wiped on drop. The body is the reply's own buffer,
/// moved to its front in place: no other copy of it is made on the way.
pub struct Response {
    status: u16,
    kept: Vec<KeptHeader>,
    body: Zeroizing<Vec<u8>>,
}

impl Response {
    /// A response of a reply that passed every check: `status` is 100 to 599, `kept` holds one
    /// entry for each kept name of the request, in its order.
    pub(crate) fn new(status: u16, kept: Vec<KeptHeader>, body: Zeroizing<Vec<u8>>) -> Response {
        Response { status, kept, body }
    }

    /// The status, 100 to 599.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The value of a kept header (ASCII case-insensitive), the last the server sent; `None`
    /// when it sent none or the request did not keep it.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.kept
            .iter()
            .find(|(kept, _)| kept.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_deref())
            .map(String::as_str)
    }

    /// The body.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// The body.
    ///
    /// It leaves the response here and is still wiped when it drops.
    pub fn into_body(self) -> Zeroizing<Vec<u8>> {
        self.body
    }
}

/// The status, the number of kept headers and the body's length; never a header name, a value
/// or the body.
impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("kept", &self.kept.len())
            .field("body_len", &self.body.len())
            .finish()
    }
}
