use std::fmt;

use zeroize::Zeroizing;

/// The name as the request gave it, and the value the server sent, if any.
pub(crate) type KeptHeader = (String, Option<Zeroizing<String>>);

/// A response: any status, the kept headers and the body. The header values and the body are wiped
/// on drop, and `Debug` shows none of them.
pub struct Response {
    status: u16,
    kept: Vec<KeptHeader>,
    body: Zeroizing<Vec<u8>>,
}

impl Response {
    /// `status` is 100 to 599, and `kept` holds one entry for each kept name of the request, in its
    /// order.
    pub(crate) fn new(status: u16, kept: Vec<KeptHeader>, body: Zeroizing<Vec<u8>>) -> Response {
        Response { status, kept, body }
    }

    /// The status, 100 to 599.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The value of a kept header, ignoring the case of `name`. `None` when the server sent none or
    /// the request did not keep it. Of a header the server sent more than once this is the last
    /// value, but on Apple systems all of them, joined by `, `.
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

    /// Takes the body, which is still wiped when it drops.
    pub fn into_body(self) -> Zeroizing<Vec<u8>> {
        self.body
    }
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("kept", &self.kept.len())
            .field("body_len", &self.body.len())
            .finish()
    }
}
