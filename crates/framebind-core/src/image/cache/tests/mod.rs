//! The image cache, through `App`: its draws are the ones each test frame scripts
//! ([`ImageCache::scripted`]), as the image element will make them, so every frame step,
//! delivery and release runs as in an app.

mod bounds;
mod frames;
mod jobs;
mod release;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::time::Duration;

use framebind_render::backend::{PictureUpload, TextureUpload};
use zeroize::Zeroizing;

use super::{Drawn, ImageCache, ImageHandle, Loader, OnGpu, Source};
use crate::image::{
    AssetPath, AssetReader, DecodeAsk, DecodedImage, FilePath, FileReader, ImageDecoder,
    ImageError, ImageHeader,
};
use crate::plugin::CancelToken;
use crate::test_support::painter;
use crate::{App, BuildCx};

/// A hang guard for waits on the pool: never reached when the code works.
pub(crate) const WAIT: Duration = Duration::from_secs(10);

const FRAME_NS: i64 = 16_666_667;

/// The ask every test draws with unless it says otherwise: 64 px a side.
pub(super) const ASK: DecodeAsk = DecodeAsk::new(64, 64);

/// An app with nothing on screen, its wake hook reporting on a channel.
pub(super) struct Harness {
    pub(super) app: App,
    now: i64,
    woke: mpsc::Receiver<()>,
}

pub(super) fn harness() -> Harness {
    let mut app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    app.set_viewport(400, 800, 1.0);
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.set_wake(Arc::new(move || {
        tx.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(())
            .ok();
    }));
    Harness { app, now: 0, woke }
}

impl Harness {
    pub(super) fn cache(&mut self) -> &mut ImageCache {
        self.app.image_cache()
    }

    /// Makes every later frame draw `handles` at [`ASK`].
    pub(super) fn show(&mut self, handles: &[&ImageHandle]) {
        self.show_at(&handles.iter().map(|h| (*h, ASK)).collect::<Vec<_>>());
    }

    pub(super) fn show_at(&mut self, draws: &[(&ImageHandle, DecodeAsk)]) {
        self.cache().scripted = draws.iter().map(|(h, a)| ((*h).clone(), *a)).collect();
    }

    /// A painted frame (the tree repainted), with what its draws found.
    pub(super) fn frame(&mut self) -> Vec<Drawn> {
        self.app.repaint_all();
        self.now += FRAME_NS;
        let frame = self.app.frame(self.now).expect("a repainted frame draws");
        self.app.recycle_scene(frame.scene);
        self.cache().seen.clone()
    }

    /// A frame nothing asked for: whether one was drawn.
    pub(super) fn frame_if_wanted(&mut self) -> bool {
        self.now += FRAME_NS;
        match self.app.frame(self.now) {
            Some(frame) => {
                self.app.recycle_scene(frame.scene);
                true
            }
            None => false,
        }
    }

    /// Waits for a wake, then delivers.
    pub(super) fn deliver_next(&mut self) -> bool {
        self.woke
            .recv_timeout(WAIT)
            .expect("a job's result wakes the host");
        self.app.deliver_plugin()
    }

    /// Delivers wake by wake until `done` holds.
    pub(super) fn deliver_until(&mut self, mut done: impl FnMut(&mut ImageCache) -> bool) {
        while !done(self.cache()) {
            self.deliver_next();
        }
    }

    /// Frames and deliveries until no handle drawn is loading: what the last frame found.
    pub(super) fn settle(&mut self) -> Vec<Drawn> {
        loop {
            let seen = self.frame();
            if !seen.contains(&Drawn::Loading) {
                return seen;
            }
            if self.cache().decoded_waiting() == 0 {
                self.deliver_next();
            }
        }
    }

    /// [`Harness::settle`], every handle drawn shown: the pictures.
    pub(super) fn settle_shown(&mut self) -> Vec<OnGpu> {
        self.settle()
            .into_iter()
            .map(|d| match d {
                Drawn::Shown(picture) => picture,
                other => panic!("a picture is not shown: {other:?}"),
            })
            .collect()
    }

    /// Delivers until `handle`'s job has ended: its entry neither queued nor decoding.
    pub(super) fn finish(&mut self, handle: &ImageHandle) {
        self.deliver_until(|cache| !matches!(cache.state_of(handle), Some("queued" | "decoding")));
    }

    pub(super) fn uploads(&mut self) -> Vec<TextureUpload> {
        self.app.take_picture_uploads()
    }
}

/// The slots of the creates and of the releases in `uploads`.
pub(super) fn steps(uploads: &[TextureUpload]) -> (Vec<u32>, Vec<u32>) {
    let mut creates = Vec::new();
    let mut releases = Vec::new();
    for upload in uploads {
        match upload {
            TextureUpload::Picture(PictureUpload::Create { slot, .. }) => {
                creates.push(slot.index());
            }
            TextureUpload::Picture(PictureUpload::Release { slot }) => {
                releases.push(slot.index());
            }
            _ => {}
        }
    }
    (creates, releases)
}

pub(super) fn bytes_handle(byte: u8) -> ImageHandle {
    let source = Source::bytes(Zeroizing::new(vec![byte; 16])).expect("within the cap");
    ImageHandle::new(source)
}

pub(super) fn asset_handle(path: &str) -> ImageHandle {
    ImageHandle::new(Source::Asset(AssetPath::new(path).expect("a valid path")))
}

/// What a [`TestDecoder`] did, shared with the test.
#[derive(Default)]
pub(crate) struct Counts {
    pub(super) headers: AtomicUsize,
    pub(super) decodes: AtomicUsize,
    pub(super) threads: Mutex<Vec<Option<String>>>,
}

impl Counts {
    pub(super) fn decodes(&self) -> usize {
        self.decodes.load(Ordering::SeqCst)
    }
}

/// A gate a decode waits at until the test opens it; each decode that reaches it reports.
#[derive(Default)]
pub(crate) struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
    entered: Mutex<Option<mpsc::Sender<()>>>,
}

impl Gate {
    /// A closed gate and the receiver of its arrivals.
    pub(crate) fn closed() -> (Arc<Gate>, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        let gate = Gate {
            entered: Mutex::new(Some(tx)),
            ..Gate::default()
        };
        (Arc::new(gate), rx)
    }

    pub(crate) fn open(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.opened.notify_all();
    }

    /// Waits for the test to open the gate. Its own hang guard is twice the test's, so a test
    /// whose wait fails fails on its own, before a decode it holds here panics and lets go of
    /// what it holds (the large-decode permit).
    fn pass(&self) {
        if let Some(tx) = &*self.entered.lock().unwrap_or_else(PoisonError::into_inner) {
            tx.send(()).ok();
        }
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            let (now, waited) = self
                .opened
                .wait_timeout(open, 2 * WAIT)
                .unwrap_or_else(PoisonError::into_inner);
            open = now;
            assert!(!waited.timed_out(), "the test opens the gate");
        }
    }
}

/// A decoder of any non-empty bytes into a solid picture of its sides, scaled down to the ask
/// (unless it ignores the ask), with a gate, a panic and counts.
pub(crate) struct TestDecoder {
    pub(super) width_px: u32,
    pub(super) height_px: u32,
    pub(super) opaque: bool,
    pub(super) ignores_ask: bool,
    /// Scales down with the aspect kept to fit the ask, as a platform decoder does, instead
    /// of cutting each side to it.
    pub(crate) keeps_aspect: bool,
    /// Bytes whose first byte is this make the decode panic.
    pub(super) panics_on: Option<u8>,
    pub(crate) gate: Option<Arc<Gate>>,
    pub(super) counts: Arc<Counts>,
}

impl TestDecoder {
    pub(crate) fn sized(width_px: u32, height_px: u32) -> TestDecoder {
        TestDecoder {
            width_px,
            height_px,
            opaque: true,
            ignores_ask: false,
            keeps_aspect: false,
            panics_on: None,
            gate: None,
            counts: Arc::default(),
        }
    }

    /// Installs it on `app` and returns its counts.
    pub(crate) fn install(self, app: &mut App) -> Arc<Counts> {
        let counts = Arc::clone(&self.counts);
        app.set_image_decoder(Some(Arc::new(self)));
        counts
    }
}

impl ImageDecoder for TestDecoder {
    fn header(&self, encoded: &[u8], _cancel: &CancelToken) -> Result<ImageHeader, ImageError> {
        self.counts.headers.fetch_add(1, Ordering::SeqCst);
        if encoded.is_empty() {
            return Err(ImageError::Malformed);
        }
        ImageHeader::new(self.width_px, self.height_px)
    }

    fn decode(
        &self,
        encoded: &[u8],
        ask: DecodeAsk,
        cancel: &CancelToken,
    ) -> Result<DecodedImage, ImageError> {
        let name = std::thread::current().name().map(str::to_owned);
        self.counts
            .threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(name);
        if let Some(gate) = &self.gate {
            gate.pass();
        }
        if self.panics_on.is_some() && encoded.first() == self.panics_on.as_ref() {
            panic!("a decoder fault");
        }
        let (mut w, mut h) = (self.width_px, self.height_px);
        if self.keeps_aspect {
            let scale = (f64::from(ask.max_width_px()) / f64::from(w))
                .min(f64::from(ask.max_height_px()) / f64::from(h))
                .min(1.0);
            w = ((f64::from(w) * scale) as u32).max(1);
            h = ((f64::from(h) * scale) as u32).max(1);
        } else if !self.ignores_ask {
            w = w.min(ask.max_width_px());
            h = h.min(ask.max_height_px());
        }
        let pixels = Zeroizing::new(vec![255; w as usize * h as usize * 4]);
        self.counts.decodes.fetch_add(1, Ordering::SeqCst);
        if cancel.is_cancelled() {
            return Err(ImageError::Cancelled);
        }
        DecodedImage::new(w, h, self.opaque, pixels)
    }
}

/// A reader of one stored file through both reader ports, counting its reads and the cap each
/// was given; with `ignores_cap` it hands back its bytes whatever the cap.
pub(super) struct TestReader {
    pub(super) len: usize,
    pub(super) ignores_cap: bool,
    pub(super) reads: AtomicUsize,
    pub(super) caps: Mutex<Vec<usize>>,
    pub(super) paths: Mutex<Vec<String>>,
}

impl TestReader {
    pub(super) fn of(len: usize) -> Arc<TestReader> {
        Arc::new(TestReader {
            len,
            ignores_cap: false,
            reads: AtomicUsize::new(0),
            caps: Mutex::default(),
            paths: Mutex::default(),
        })
    }

    pub(super) fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn read(&self, path: &str, max_bytes: usize) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.caps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(max_bytes);
        self.paths
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path.to_owned());
        // A real reader finds the size before it reads: past the cap it reads nothing.
        if self.len > max_bytes && !self.ignores_cap {
            return Err(ImageError::TooLarge);
        }
        Ok(Zeroizing::new(vec![1; self.len]))
    }
}

impl AssetReader for TestReader {
    fn read(
        &self,
        path: &AssetPath,
        max_bytes: usize,
        _cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        TestReader::read(self, path.as_str(), max_bytes)
    }
}

impl FileReader for TestReader {
    fn read(
        &self,
        path: &FilePath,
        max_bytes: usize,
        _cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        TestReader::read(self, path.as_str(), max_bytes)
    }
}
