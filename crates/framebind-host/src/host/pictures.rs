//! The host's part in the app's pictures: the picture steps that ride with the text painter's
//! uploads, and the failed slots the render thread hands back.

use framebind_render::backend::TextureUpload;

use super::HostCore;

impl HostCore {
    /// The upload steps waiting for the renderer: the text painter's (both atlases), then the
    /// picture slots' ([`App::take_picture_uploads`](framebind_core::App::take_picture_uploads)),
    /// for a frame packet or a purge. No heap when neither has a step; a frame with both moves
    /// the picture steps onto the end of the painter's list.
    pub(super) fn uploads_to_send(&mut self) -> Vec<TextureUpload> {
        let mut uploads = self.app.text_painter_mut().take_uploads();
        let pictures = self.app.take_picture_uploads();
        if uploads.is_empty() {
            uploads = pictures;
        } else {
            uploads.extend(pictures);
        }
        uploads
    }

    /// Hands the app the picture slots the render thread reported failed
    /// ([`App::pictures_failed`](framebind_core::App::pictures_failed)), when there are any:
    /// true then, as the app wants a frame for them. A lock and a copy of a 16-byte set: no heap.
    pub(super) fn hand_over_failed_pictures(&mut self) -> bool {
        let Some(render) = &self.render else {
            return false;
        };
        let failed = render.take_failed_pictures();
        if failed.is_empty() {
            return false;
        }
        self.app.pictures_failed(failed);
        true
    }
}
