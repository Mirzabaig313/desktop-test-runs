//! Fake image ports, so app and widget tests show pictures with no platform: [`FakeDecoder`]
//! reads a small test format ([`FakeDecoder::encode`]) and answers scripted errors, with a
//! gate a test opens; [`FakeAssets`] holds asset bytes in memory.
//! [`TestApp::with_decoder`](crate::TestApp::with_decoder) installs a decoder before the
//! first frame.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_core::image::{
    AssetPath, AssetReader, DecodeAsk, DecodedImage, ImageDecoder, ImageError, ImageHeader,
    MAX_DECODED_IMAGE_BYTES, Zeroizing,
};
use framebind_core::plugin::CancelToken;

/// The first bytes of the test format.
const MAGIC: &[u8; 4] = b"FBTI";

/// The test format's length: the magic, the width and height as little-endian `u32`s, and one
/// RGBA colour.
const ENCODED_LEN: usize = 16;

/// How long a decode waits at a closed gate before it panics: a hang guard only, since the
/// gate opens when its [`Gate`] is opened or dropped.
const GATE_HANG_GUARD: Duration = Duration::from_secs(30);

/// Locks a fake's state. No user code runs under these locks, so a lock poisoned by a panic
/// elsewhere in the test still guards whole values.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Err(Cancelled)` once `cancel` is cancelled. Called with none of the fakes' locks held:
/// `is_cancelled` takes the token's own lock.
fn check(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    Ok(())
}

/// A decoder of the test format: each picture is one solid colour, so a test can declare any
/// sides in 16 bytes. [`decode`](ImageDecoder::decode) scales the sides down to fit the ask
/// with the aspect kept, never up, and premultiplies the colour.
///
/// Scripted errors answer the next calls in order, [`header`](ImageDecoder::header) and
/// `decode` apart; a closed gate parks every decode until the test opens it. It counts both
/// calls. Its `Debug` prints the counts only.
///
/// Each call is counted, then answers [`ImageError::Cancelled`] if its token is cancelled,
/// with no scripted error used; then a scripted error answers. A decode then passes the gate
/// and checks its token again, so a token cancelled while the gate holds it answers
/// `Cancelled` when the gate opens.
#[derive(Default)]
pub struct FakeDecoder {
    script: Mutex<Script>,
    gate: Mutex<Option<Arc<GateShared>>>,
}

#[derive(Default)]
struct Script {
    header_errors: VecDeque<ImageError>,
    decode_errors: VecDeque<ImageError>,
    headers: u32,
    decodes: u32,
}

impl FakeDecoder {
    /// A decoder with no scripted error and an open gate.
    pub fn new() -> FakeDecoder {
        FakeDecoder::default()
    }

    /// A picture in the test format: `width_px` by `height_px` of `rgba` (straight, not
    /// premultiplied). It decodes as opaque when the alpha is 255.
    pub fn encode(width_px: u32, height_px: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut encoded = Vec::with_capacity(ENCODED_LEN);
        encoded.extend_from_slice(MAGIC);
        encoded.extend_from_slice(&width_px.to_le_bytes());
        encoded.extend_from_slice(&height_px.to_le_bytes());
        encoded.extend_from_slice(&rgba);
        encoded
    }

    /// The next [`header`](ImageDecoder::header) call answers `error`; several queue in order.
    pub fn fail_next_header(&self, error: ImageError) {
        lock(&self.script).header_errors.push_back(error);
    }

    /// The next [`decode`](ImageDecoder::decode) call answers `error`; several queue in order.
    pub fn fail_next_decode(&self, error: ImageError) {
        lock(&self.script).decode_errors.push_back(error);
    }

    /// How many [`header`](ImageDecoder::header) calls were made.
    pub fn headers(&self) -> u32 {
        lock(&self.script).headers
    }

    /// How many [`decode`](ImageDecoder::decode) calls were made, parked ones included.
    pub fn decodes(&self) -> u32 {
        lock(&self.script).decodes
    }

    /// Closes the gate: every decode from now on parks before it decodes until the returned
    /// [`Gate`] is opened or dropped.
    pub fn close_gate(&self) -> Gate {
        let (parked_tx, parked) = mpsc::channel();
        let shared = Arc::new(GateShared {
            open: Mutex::new(false),
            opened: Condvar::new(),
            parked_tx: Mutex::new(parked_tx),
        });
        *lock(&self.gate) = Some(Arc::clone(&shared));
        Gate { shared, parked }
    }

    fn pass_gate(&self) {
        let Some(shared) = lock(&self.gate).clone() else {
            return;
        };
        // The gate's two locks nest in one order only: `open`, then `parked_tx`.
        let open = lock(&shared.open);
        if *open {
            return;
        }
        // The test may have stopped watching; a decode parks all the same.
        let _ = lock(&shared.parked_tx).send(());
        let (open, waited) = shared
            .opened
            .wait_timeout_while(open, GATE_HANG_GUARD, |open| !*open)
            .unwrap_or_else(PoisonError::into_inner);
        drop(open);
        assert!(
            !waited.timed_out(),
            "the fake decoder's gate stayed closed past its hang guard"
        );
    }
}

impl std::fmt::Debug for FakeDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let script = lock(&self.script);
        f.debug_struct("FakeDecoder")
            .field("headers", &script.headers)
            .field("decodes", &script.decodes)
            .finish_non_exhaustive()
    }
}

impl ImageDecoder for FakeDecoder {
    fn header(&self, encoded: &[u8], cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        let cancelled = check(cancel);
        let mut script = lock(&self.script);
        script.headers += 1;
        cancelled?;
        if let Some(error) = script.header_errors.pop_front() {
            return Err(error);
        }
        drop(script);
        read_header(encoded).map(|(header, _)| header)
    }

    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        let cancelled = check(cancel);
        let mut script = lock(&self.script);
        script.decodes += 1;
        cancelled?;
        let scripted = script.decode_errors.pop_front();
        drop(script);
        self.pass_gate();
        check(cancel)?;
        if let Some(error) = scripted {
            return Err(error);
        }
        let (header, rgba) = read_header(encoded)?;
        let (width_px, height_px) = fit(header, ask);
        let len = width_px as usize * height_px as usize * 4;
        if len > MAX_DECODED_IMAGE_BYTES {
            return Err(ImageError::TooManyPixels);
        }
        let alpha = u16::from(rgba[3]);
        let premultiplied = rgba.map(|c| ((u16::from(c) * alpha + 127) / 255) as u8);
        let mut pixels = Zeroizing::new(vec![0_u8; len]);
        let (rows, _) = pixels.as_chunks_mut::<4>();
        for pixel in rows {
            *pixel = [
                premultiplied[0],
                premultiplied[1],
                premultiplied[2],
                rgba[3],
            ];
        }
        DecodedImage::new(width_px, height_px, rgba[3] == 255, pixels)
    }
}

/// The checked header and the colour of a picture in the test format.
fn read_header(encoded: &[u8]) -> Result<(ImageHeader, [u8; 4]), ImageError> {
    let Some((magic, rest)) = encoded.split_first_chunk::<4>() else {
        return Err(ImageError::Malformed);
    };
    if magic != MAGIC {
        return Err(ImageError::Unsupported);
    }
    let Ok(rest) = <&[u8; ENCODED_LEN - 4]>::try_from(rest) else {
        return Err(ImageError::Malformed);
    };
    let [w0, w1, w2, w3, h0, h1, h2, h3, r, g, b, a] = *rest;
    let header = ImageHeader::new(
        u32::from_le_bytes([w0, w1, w2, w3]),
        u32::from_le_bytes([h0, h1, h2, h3]),
    )?;
    Ok((header, [r, g, b, a]))
}

/// The header's sides scaled down to fit `ask` with the aspect kept, each at least 1.
fn fit(header: ImageHeader, ask: DecodeAsk) -> (u32, u32) {
    let (w, h) = (u64::from(header.width_px()), u64::from(header.height_px()));
    let (max_w, max_h) = (
        u64::from(ask.max_width_px()),
        u64::from(ask.max_height_px()),
    );
    if w <= max_w && h <= max_h {
        return (header.width_px(), header.height_px());
    }
    // The tighter side sets the scale: width bound when w / max_w >= h / max_h.
    let (fw, fh) = if w * max_h >= h * max_w {
        (max_w, (h * max_w / w).max(1))
    } else {
        ((w * max_h / h).max(1), max_h)
    };
    // Both are at most an ask side, which `DecodeAsk` keeps within `u32`.
    (fw as u32, fh as u32)
}

/// The closed gate of a [`FakeDecoder`]: decodes park at it until it is opened or dropped.
pub struct Gate {
    shared: Arc<GateShared>,
    parked: Receiver<()>,
}

struct GateShared {
    open: Mutex<bool>,
    opened: Condvar,
    parked_tx: Mutex<Sender<()>>,
}

impl Gate {
    /// Waits at most `timeout` (a hang guard) for one more decode to park at the gate; true
    /// when one did.
    pub fn wait_parked(&self, timeout: Duration) -> bool {
        self.parked.recv_timeout(timeout).is_ok()
    }

    /// Opens the gate: every parked decode goes on, and later decodes pass.
    pub fn open(self) {
        drop(self);
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        *lock(&self.shared.open) = true;
        self.shared.opened.notify_all();
    }
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate").finish_non_exhaustive()
    }
}

/// An asset reader over bytes held in memory: a read with a cancelled token answers
/// [`ImageError::Cancelled`], a path with no bytes [`ImageError::NotFound`], one with more
/// than the cap [`ImageError::TooLarge`], and a scripted error answers every read of its path.
/// It counts reads. Its `Debug` prints the
/// counts only, never a path or a byte.
#[derive(Default)]
pub struct FakeAssets {
    state: Mutex<AssetsState>,
}

#[derive(Default)]
struct AssetsState {
    files: HashMap<String, Zeroizing<Vec<u8>>>,
    errors: HashMap<String, ImageError>,
    reads: u32,
}

impl FakeAssets {
    /// A reader with no assets.
    pub fn new() -> FakeAssets {
        FakeAssets::default()
    }

    /// Stores `bytes` under `path`, replacing what was there.
    pub fn insert(&self, path: &str, bytes: Vec<u8>) {
        lock(&self.state)
            .files
            .insert(path.to_owned(), Zeroizing::new(bytes));
    }

    /// Every read of `path` from now on answers `error`.
    pub fn fail(&self, path: &str, error: ImageError) {
        lock(&self.state).errors.insert(path.to_owned(), error);
    }

    /// How many reads were made.
    pub fn reads(&self) -> u32 {
        lock(&self.state).reads
    }
}

impl std::fmt::Debug for FakeAssets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = lock(&self.state);
        f.debug_struct("FakeAssets")
            .field("assets", &state.files.len())
            .field("reads", &state.reads)
            .finish_non_exhaustive()
    }
}

impl AssetReader for FakeAssets {
    fn read(
        &self,
        path: &AssetPath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        let cancelled = check(cancel);
        let mut state = lock(&self.state);
        state.reads += 1;
        cancelled?;
        if let Some(&error) = state.errors.get(path.as_str()) {
            return Err(error);
        }
        let bytes = state.files.get(path.as_str()).ok_or(ImageError::NotFound)?;
        if bytes.len() > max_bytes {
            return Err(ImageError::TooLarge);
        }
        Ok(Zeroizing::new(bytes.to_vec()))
    }
}
