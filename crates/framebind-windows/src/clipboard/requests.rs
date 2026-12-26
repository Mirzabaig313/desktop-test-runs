//! The app's clipboard requests, kept by the shell's input until the window carries them out, and
//! the answers the window hands back to the app.
//!
//! A request is never carried out inside a call into the app: the core is borrowed there, and
//! `EmptyClipboard` sends the window `WM_DESTROYCLIPBOARD` at once. So the input keeps the last
//! request of each kind here, its text wiped when it is replaced or dropped, and the window takes
//! them once its client returned (`crate::window::state`).

use framebind_core::image::Zeroizing;
use framebind_core::{ElementId, PlatformRequest};
use framebind_host::host::HostCore;

/// A copy the app asked for, until the window puts it on the clipboard. Its text is UTF-8, as the
/// app gave it, and is wiped on drop.
pub(crate) struct CopyRequest {
    pub(crate) text: Zeroizing<Vec<u8>>,
    pub(crate) sensitive: bool,
    pub(crate) serial: u64,
}

/// The clipboard's requests taken since the window last took them: the last of each kind. A newer
/// copy replaces an older one, whose text is wiped (only the last would stay on the clipboard).
/// The three slots are the room, so keeping a request allocates nothing. It has no `Debug`: it
/// holds clipboard text.
#[derive(Default)]
pub(crate) struct ClipRequests {
    pub(crate) copy: Option<CopyRequest>,
    pub(crate) clear: Option<u64>,
    /// A paste was asked for, into the element that had the focus then.
    pub(crate) paste: Option<Option<ElementId>>,
}

impl std::fmt::Debug for ClipRequests {
    /// Lengths only: a copy's text is never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipRequests")
            .field("copy_len", &self.copy.as_ref().map(|copy| copy.text.len()))
            .field("clear", &self.clear)
            .field("paste", &self.paste.is_some())
            .finish()
    }
}

impl ClipRequests {
    /// Keeps `request` when it is the clipboard's, and hands any other back. A paste is for
    /// `focused`, the element that has the focus as the app asks for it. No heap operation.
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

    /// Whether no request waits.
    pub(crate) fn is_empty(&self) -> bool {
        self.copy.is_none() && self.clear.is_none() && self.paste.is_none()
    }
}

/// The clipboard's text read for a paste, for the element that had the focus when the app asked:
/// UTF-16 units with no terminating NUL, wiped on drop. No `Debug`: it is clipboard text.
pub(crate) struct Pasted {
    pub(crate) target: Option<ElementId>,
    pub(crate) units: Zeroizing<Vec<u16>>,
}

/// What the window hands back to the app once it carried the requests out.
#[derive(Default)]
pub(crate) struct ClipAnswers {
    /// The clipboard took the copy with this serial: a cut's text may go now.
    pub(crate) copied: Option<u64>,
    /// The paste's text.
    pub(crate) pasted: Option<Pasted>,
}

/// Tells the app what came of its clipboard requests: a copy the clipboard took lets a cut's
/// text go; a paste's text goes to the app only while the element that had the focus when the
/// app asked for it still has it, and is wiped after either way. True when a frame is wanted.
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
