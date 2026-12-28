//! The app's clipboard requests, kept until the window carries them out, and the answers for the
//! app.
//!
//! They cannot be carried out inside a call into the app: the core is borrowed there, and
//! `EmptyClipboard` sends the window a message at once.

use framebind_core::image::Zeroizing;
use framebind_core::{ElementId, PlatformRequest};
use framebind_host::host::HostCore;

/// `text` is UTF-8 and wiped on drop.
pub(crate) struct CopyRequest {
    pub(crate) text: Zeroizing<Vec<u8>>,
    pub(crate) sensitive: bool,
    pub(crate) serial: u64,
}

/// The last request of each kind. A newer copy replaces an older one, whose text is wiped.
#[derive(Default)]
pub(crate) struct ClipRequests {
    pub(crate) copy: Option<CopyRequest>,
    pub(crate) clear: Option<u64>,
    /// The element that had the focus when the app asked for a paste.
    pub(crate) paste: Option<Option<ElementId>>,
}

impl std::fmt::Debug for ClipRequests {
    /// Never prints the text.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipRequests")
            .field("copy_len", &self.copy.as_ref().map(|copy| copy.text.len()))
            .field("clear", &self.clear)
            .field("paste", &self.paste.is_some())
            .finish()
    }
}

impl ClipRequests {
    /// Keeps a clipboard request and hands any other back. `focused` is the element a paste goes
    /// to.
    pub(crate) fn take(
        &mut self,
        request: PlatformRequest,
        focused: Option<ElementId>,
    ) -> Option<PlatformRequest> {
        match request {
            PlatformRequest::Copy {
                text,
                sensitive,
                serial,
            } => {
                self.copy = Some(CopyRequest {
                    text: Zeroizing::new(text.into_bytes()),
                    sensitive,
                    serial,
                });
            }
            PlatformRequest::ClearClipboard { serial } => self.clear = Some(serial),
            PlatformRequest::Paste => self.paste = Some(focused),
            other => return Some(other),
        }
        None
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.copy.is_none() && self.clear.is_none() && self.paste.is_none()
    }
}

/// The text read for a paste, without a NUL. It has no `Debug`, since it is clipboard text.
pub(crate) struct Pasted {
    pub(crate) target: Option<ElementId>,
    pub(crate) units: Zeroizing<Vec<u16>>,
}

#[derive(Default)]
pub(crate) struct ClipAnswers {
    /// The clipboard took the copy with this serial, so a cut may delete its text.
    pub(crate) copied: Option<u64>,
    pub(crate) pasted: Option<Pasted>,
}

/// Hands the answers to the app. A paste is dropped if the focus has moved since the app asked for
/// it. True when a frame is wanted.
pub(crate) fn tell_app(core: &mut HostCore, answers: ClipAnswers) -> bool {
    let mut wanted = false;
    if let Some(serial) = answers.copied.and_then(|serial| i64::try_from(serial).ok()) {
        wanted |= core.copied(serial);
    }
    if let Some(pasted) = answers.pasted
        && pasted.target == core.focused_element()
    {
        wanted |= core.paste(&pasted.units);
    }
    wanted
}
