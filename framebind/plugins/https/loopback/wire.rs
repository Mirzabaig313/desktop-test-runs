//! The SEND request the tests put on the channel, and the reply read back, both in the layout of
//! `plugins/https/wire-vectors.txt`.

use framebind_core::plugin::Writer;

const GET: u8 = 0;
const POST: u8 = 1;

/// One SEND request to the test's port, to `localhost` unless [`at_host`](Self::at_host) names
/// another host.
pub struct Wire {
    host: &'static str,
    port: u32,
    method: u8,
    path: String,
    headers: Vec<(String, Vec<u8>)>,
    kept: Vec<String>,
    connect_timeout_ms: u32,
    deadline_ms: u32,
    max_body_bytes: u32,
    body: Option<Vec<u8>>,
}

impl Wire {
    /// A `GET` with a deadline of 10 s and the largest body cap.
    pub fn get(port: u16, path: &str) -> Wire {
        Wire {
            host: "localhost",
            port: u32::from(port),
            method: GET,
            path: path.to_owned(),
            headers: Vec::new(),
            kept: Vec::new(),
            connect_timeout_ms: 10_000,
            deadline_ms: 10_000,
            max_body_bytes: 33_554_432,
            body: None,
        }
    }

    pub fn post(port: u16, path: &str, body: Vec<u8>) -> Wire {
        let mut wire = Wire::get(port, path);
        wire.method = POST;
        wire.headers.push((
            "Content-Type".to_owned(),
            b"application/octet-stream".to_vec(),
        ));
        wire.body = Some(body);
        wire
    }

    pub fn header(mut self, name: &str, value: &[u8]) -> Wire {
        self.headers.push((name.to_owned(), value.to_vec()));
        self
    }

    pub fn keep(mut self, name: &str) -> Wire {
        self.kept.push(name.to_owned());
        self
    }

    pub fn deadline_ms(mut self, ms: u32) -> Wire {
        self.deadline_ms = ms;
        self
    }

    pub fn connect_timeout_ms(mut self, ms: u32) -> Wire {
        self.connect_timeout_ms = ms;
        self
    }

    #[cfg(not(target_os = "windows"))]
    pub fn at_host(mut self, host: &'static str) -> Wire {
        self.host = host;
        self
    }

    /// `method` is the method's byte in the message.
    pub fn method(mut self, method: u8) -> Wire {
        self.method = method;
        self
    }

    pub fn cap(mut self, bytes: u32) -> Wire {
        self.max_body_bytes = bytes;
        self
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(1)
            .str(self.host)
            .u32(self.port)
            .u8(self.method)
            .str(&self.path);
        w.list_len(u32::try_from(self.headers.len()).expect("a test's few headers"));
        for (name, value) in &self.headers {
            w.str(name).bytes(value);
        }
        w.list_len(u32::try_from(self.kept.len()).expect("a test's few names"));
        for name in &self.kept {
            w.str(name);
        }
        w.u32(self.connect_timeout_ms)
            .u32(self.deadline_ms)
            .u32(self.max_body_bytes);
        match &self.body {
            None => w.none(),
            Some(body) => w.some().bytes(body),
        };
        w.finish()
    }
}

#[derive(Debug)]
pub struct Reply {
    pub status: u32,
    pub kept: Vec<Option<String>>,
    pub body: Vec<u8>,
}

impl Reply {
    /// Panics on a reply that is not well formed.
    pub fn decode(bytes: &[u8]) -> Reply {
        let mut at = 0;
        assert_eq!(bytes[at], 1, "the reply's version");
        at += 1;
        let status = u32_at(bytes, &mut at);
        let count = u32_at(bytes, &mut at);
        let mut kept = Vec::new();
        for _ in 0..count {
            let tag = bytes[at];
            at += 1;
            kept.push((tag == 1).then(|| {
                let value = bytes_at(bytes, &mut at);
                String::from_utf8(value.to_vec()).expect("a kept value is ASCII")
            }));
        }
        let body = bytes_at(bytes, &mut at).to_vec();
        assert_eq!(at, bytes.len(), "nothing after the body");
        Reply { status, kept, body }
    }
}

fn u32_at(bytes: &[u8], at: &mut usize) -> u32 {
    let value = u32::from_le_bytes(bytes[*at..*at + 4].try_into().expect("four bytes"));
    *at += 4;
    value
}

fn bytes_at<'a>(bytes: &'a [u8], at: &mut usize) -> &'a [u8] {
    let len = usize::try_from(u32_at(bytes, at)).expect("a u32 fits");
    let value = &bytes[*at..*at + len];
    *at += len;
    value
}
