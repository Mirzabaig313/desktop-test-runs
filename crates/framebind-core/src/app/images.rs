//! The app's pictures: the ports a host installs and the host's calls to the image cache.

use std::sync::Arc;

use framebind_render::backend::{SlotSet, TextureUpload};

use super::App;
#[cfg(doc)]
use crate::BuildCx;
#[cfg(test)]
use crate::image::cache::ImageCache;
use crate::image::{AssetReader, FileReader, ImageDecoder, ImageStats};
#[cfg(doc)]
use crate::image::{ImageError, MAX_KEPT_ENCODED_BYTES};

impl App {
    /// Installs the platform's image decoder, or removes it with `None`. A decode job that has
    /// started keeps its own clone until it ends.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_image_decoder(&mut self, decoder: Option<Arc<dyn ImageDecoder>>) {
        self.images.set_decoder(decoder);
    }

    /// Installs the reader of the app's bundled assets, or removes it with `None`. A job that has
    /// started keeps its own clone until it ends, so a host may free what the reader uses only once
    /// the reader drops.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_asset_reader(&mut self, reader: Option<Arc<dyn AssetReader>>) {
        self.images.set_asset_reader(reader);
    }

    /// Installs the reader of files named by an absolute path, or removes it with `None`. A job
    /// that has started keeps its own clone until it ends.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_file_reader(&mut self, reader: Option<Arc<dyn FileReader>>) {
        self.images.set_file_reader(reader);
    }

    /// Sets whether pictures keep their encoded bytes, so that they decode again after the
    /// background or a lost surface without another read. The host calls it once at start. Off by
    /// default.
    ///
    /// At most [`MAX_KEPT_ENCODED_BYTES`] are kept, and the least recently drawn picture is dropped
    /// first. [`App::wipe_sensitive`] drops the bytes in any case. Turning the switch off does not
    /// drop bytes already kept.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_keep_pictures_in_background(&mut self, keep: bool) {
        self.images.set_keep_encoded(keep);
    }

    /// Takes the picture steps queued since the last call, in order. The host sends them after the
    /// text painter's uploads ([`App::text_painter_mut`]) in the frame packet, or in a purge after
    /// [`App::release_pictures`]. A create's pixels are wiped when the step drops.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_picture_uploads(&mut self) -> Vec<TextureUpload> {
        self.images.take_uploads()
    }

    /// Takes every picture off the GPU, for the move to the background or a lock. Cancels the
    /// running decodes, drops the waiting ones and queues a release of every picture's slot
    /// ([`App::take_picture_uploads`]). If it queued one, it also asks for a renderer purge
    /// ([`App::take_purge_request`]).
    ///
    /// With `keep_encoded`, the pictures drawn in the last two frames whose bytes were kept
    /// ([`App::set_keep_pictures_in_background`]) decode again from them. The next frame draws no
    /// picture until it is decoded again. The app's image handles stay valid.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn release_pictures(&mut self, keep_encoded: bool) {
        if self.images.release(keep_encoded) {
            self.purge_asked = true;
        }
    }

    /// Tells the app that the renderer has a new surface. Every picture on the GPU is lost and
    /// decodes again when next drawn. The steps queued for the old surface are dropped.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn images_lost(&mut self) {
        self.images.lost();
    }

    /// Tells the app that the renderer refused the creates of `slots`. Each picture is decoded and
    /// sent once more, and fails with [`ImageError::OutOfMemory`] the second time. A frame is
    /// wanted afterwards.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn pictures_failed(&mut self, slots: SlotSet) {
        self.images.failed(slots);
    }

    /// What the image cache did, for the host's log.
    pub fn image_stats(&self) -> ImageStats {
        self.images.stats()
    }

    /// Writes the image states the last paint changed into their signals ([`BuildCx::image_state`])
    /// and runs the effects.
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
            // No tree borrow is held: `set` only queues effects, which run at the flush.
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

    #[cfg(test)]
    pub(crate) fn image_cache(&mut self) -> &mut ImageCache {
        &mut self.images
    }
}
