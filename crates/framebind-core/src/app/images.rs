//! The app's pictures: the ports a host installs, the image cache's host-facing calls (the
//! picture steps, the background's release, a lost surface, failed uploads, the keep switch)
//! and its statistics.

use std::sync::Arc;

use framebind_render::backend::{SlotSet, TextureUpload};

use super::App;
#[cfg(doc)]
use crate::BuildCx;
#[cfg(test)]
use crate::image::cache::ImageCache;
use crate::image::{AssetReader, FileReader, ImageDecoder, ImageStats};
// Named only by the doc links.
#[cfg(doc)]
use crate::image::{ImageError, MAX_KEPT_ENCODED_BYTES};

impl App {
    /// Installs the platform's image decoder, or with `None` removes it: the host's call, made
    /// once at start, and with `None` at its end. A later call replaces it, and the app drops
    /// its clone of the old one. A decode job that started holds its own clone until it ends.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_image_decoder(&mut self, decoder: Option<Arc<dyn ImageDecoder>>) {
        self.images.set_decoder(decoder);
    }

    /// Installs the reader of the app's bundled assets, or with `None` removes it: the host's
    /// call, made once at start, and with `None` before the host frees what the reader uses. A
    /// later call replaces it, and the app drops its clone of the old one. A job that started
    /// holds its own clone until it ends, so the host frees what the reader uses only once the
    /// reader drops.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_asset_reader(&mut self, reader: Option<Arc<dyn AssetReader>>) {
        self.images.set_asset_reader(reader);
    }

    /// Installs the reader of files named by an absolute path, or with `None` removes it: the
    /// host's call, made once at start, and with `None` at its end. A later call replaces it,
    /// and the app drops its clone of the old one. A job that started holds its own clone
    /// until it ends.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_file_reader(&mut self, reader: Option<Arc<dyn FileReader>>) {
        self.images.set_file_reader(reader);
    }

    /// Sets the app's switch to keep its pictures through the background: the host's call,
    /// made once at start from the app's config. While it is on, each picture read from an
    /// asset, a file or a loader keeps its encoded bytes (wiped, at most
    /// [`MAX_KEPT_ENCODED_BYTES`], the least recently drawn dropped first), so
    /// [`App::release_pictures`] with `keep_encoded` and [`App::images_lost`] decode again from
    /// memory, with no read. A lock ([`App::wipe_sensitive`]) drops the kept bytes whatever the
    /// switch. Off by default; turning it off keeps no more bytes and drops none.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_keep_pictures_in_background(&mut self, keep: bool) {
        self.images.set_keep_encoded(keep);
    }

    /// The picture steps queued since the last call, in order, for the host to send after the
    /// text painter's uploads ([`App::text_painter_mut`]) in the frame packet, or in a purge
    /// after [`App::release_pictures`]. A create's pixels are moved in, never copied, and are
    /// wiped when the step drops.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_picture_uploads(&mut self) -> Vec<TextureUpload> {
        self.images.take_uploads()
    }

    /// Takes every picture off the GPU for the move to the background (the host's call) or a
    /// lock ([`App::wipe_sensitive`] makes it with `false`). It cancels every running decode,
    /// drops the waiting ones and every result that comes back from one, wiped, and queues a
    /// release of every picture's slot ([`App::take_picture_uploads`]). With `keep_encoded`,
    /// each picture drawn in the last two frames whose encoded bytes the keep switch kept
    /// ([`App::set_keep_pictures_in_background`]) keeps them and its key, and decodes again
    /// from them when drawn; every other picture drops with its key. When it queued a release
    /// it asks for a renderer purge ([`App::take_purge_request`]), which carries the releases.
    ///
    /// Nothing on screen changes until the next frame, which draws no picture until each is
    /// decoded again. The app's handles are its own and live on.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn release_pictures(&mut self, keep_encoded: bool) {
        if self.images.release(keep_encoded) {
            self.purge_asked = true;
        }
    }

    /// The renderer's surface is new (the host's call on attach and on frames it could not
    /// draw): every picture on the GPU is lost with the old surface and decodes again when next
    /// drawn, from its kept bytes when it has some. The steps queued for the old surface drop,
    /// wiped.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn images_lost(&mut self) {
        self.images.lost();
    }

    /// The renderer refused the creates of `slots` (the host's call with each frame's failed
    /// slots): each picture is decoded and sent once more when next drawn, and fails
    /// [`ImageError::OutOfMemory`] the second time. A frame is wanted after it, so the elements
    /// that draw those pictures show the change.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn pictures_failed(&mut self, slots: SlotSet) {
        self.images.failed(slots);
    }

    /// What the image cache did, for the host's `images=` log line. It allocates nothing.
    pub fn image_stats(&self) -> ImageStats {
        self.images.stats()
    }

    /// After a paint: writes the state each image element's paint found changed into the
    /// element's signal ([`BuildCx::image_state`]), then runs the effects it drives. A paint
    /// that changed none costs nothing here, and the list keeps its room (guideline 47).
    pub(super) fn publish_image_states(&mut self) {
        let mut wrote = false;
        let count = self.walk.image_changes().len();
        for i in 0..count {
            let id = self.walk.image_changes()[i];
            let found = {
                let tree = self.tree.borrow();
                let image = tree.elements.get(id).and_then(|e| e.image.as_deref());
                image.map(|image| (image.state, image.drawn))
            };
            let Some((signal, state)) = found else {
                continue;
            };
            // No tree borrow is held here: `set` only queues effects, which run at the flush.
            wrote |= self.rt.enter(|| {
                let changed = signal.try_with(|old| *old != state) == Some(true);
                if changed {
                    signal.set(state);
                }
                changed
            });
        }
        self.walk.image_changes().clear();
        if wrote {
            self.flush();
        }
    }

    /// The image cache, for tests.
    #[cfg(test)]
    pub(crate) fn image_cache(&mut self) -> &mut ImageCache {
        &mut self.images
    }
}
