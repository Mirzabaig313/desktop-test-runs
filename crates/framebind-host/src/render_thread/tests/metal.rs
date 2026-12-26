//! The render thread drives `MetalBackend` over a `CAMetalLayer` that is in no window.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::mpsc::{Sender, channel};

use super::*;
use framebind_render::backend::{RenderBackend, Warning};
use framebind_render::metal::MetalBackend;
use framebind_render::renderer_config::RendererConfig;
use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2_quartz_core::CAMetalLayer;

/// `CGSize`, for the layer's `drawableSize`: the binding has `drawableSize` only with
/// `objc2-core-foundation`, a crate no framework crate uses.
#[repr(C)]
#[derive(Clone, Copy)]
struct DrawableSize {
    width: f64,
    height: f64,
}

// SAFETY: two doubles, as `CGSize` is.
unsafe impl Encode for DrawableSize {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]);
}

// SAFETY: as above.
unsafe impl RefEncode for DrawableSize {
    const ENCODING_REF: Encoding = Encoding::Pointer(&<Self as Encode>::ENCODING);
}

/// A new `CAMetalLayer` in no window, with its drawable size set to `size` as a view sets it.
fn windowless_layer(size: Size) -> Retained<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    let size = DrawableSize {
        width: f64::from(size.w),
        height: f64::from(size.h),
    };
    // SAFETY: `setDrawableSize:` takes one `CGSize` and returns nothing.
    let () = unsafe { msg_send![&*layer, setDrawableSize: size] };
    layer
}

/// A `MetalBackend` that tells the test after each draw how many frames it has presented, so the
/// test waits on a channel and not on the clock.
struct Counting {
    inner: MetalBackend,
    drawn: Sender<u64>,
}

impl Backend for Counting {
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        self.inner.resize(size)
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        let result = self.inner.draw(frame);
        self.drawn
            .send(self.inner.presented_frames())
            .expect("the test waits");
        result
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        self.inner.purge(purge)
    }
}

impl RenderBackend for Counting {
    fn take_warnings(&mut self) -> Vec<Warning> {
        self.inner.take_warnings()
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        self.inner.take_spare_scene()
    }

    fn stale(&self) -> bool {
        self.inner.stale()
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        self.inner.redraw()
    }

    fn presented_frames(&self) -> u64 {
        self.inner.presented_frames()
    }
}

#[test]
fn the_render_thread_drives_the_backend() {
    let size = Size { w: 64, h: 64 };
    let layer = windowless_layer(size);
    let layer_ptr = NonNull::from(&*layer).cast::<c_void>();
    // SAFETY: `layer` is live for the call and outlives the backend, which holds its own
    // reference; the call is not on the main thread, which only matters for a layer in a view,
    // and nothing else uses this layer.
    let made = unsafe { MetalBackend::new(layer_ptr, size, &RendererConfig::new()) };
    let backend = match made {
        Ok(backend) => backend,
        Err(RenderError::Unsupported("metal"))
            if std::env::var("FRAMEBIND_METAL_TESTS").as_deref() == Ok("skip") =>
        {
            println!("no Metal device: FRAMEBIND_METAL_TESTS=skip skips this test");
            return;
        }
        Err(error) => panic!("{error:?}"),
    };
    let (sender, drawn) = channel();
    let progress = Arc::new(FrameProgress::default());
    let (_, log) = recording_log();
    let rt = RenderThread::spawn_with_progress(
        Box::new(Counting {
            inner: backend,
            drawn: sender,
        }),
        Box::new(log),
        Arc::clone(&progress),
    );
    rt.submit(packet(1));
    assert_eq!(drawn.recv_timeout(WAIT).expect("frame 1"), 1);
    rt.submit(packet(2));
    assert_eq!(drawn.recv_timeout(WAIT).expect("frame 2"), 2);
    rt.stop();
    assert_eq!(progress.submitted(), 2);
    assert_eq!(progress.presented(), 2);
    drop(layer);
}
