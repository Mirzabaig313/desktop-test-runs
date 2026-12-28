//! The host's part in uploading the app's pictures.

use framebind_render::backend::TextureUpload;

use super::HostCore;

impl HostCore {
    /// The waiting uploads: the text painter's, then the pictures'. Does not allocate if there is
    /// only one kind.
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

    /// Tells the app which picture slots failed on the render thread. True if there were any, since
    /// the app then wants a frame.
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
