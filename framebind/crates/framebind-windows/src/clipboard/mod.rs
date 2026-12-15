//! The clipboard's decisions on Windows: what `GetClipboardOwner` and
//! `GetClipboardSequenceNumber` report as the owner the shared [`ClipPolicy`] compares, which
//! copies it can watch over, and what the clipboard's messages ask of the host. It holds no
//! clipboard text: the host keeps and wipes its own copy.
//!
//! A copy is one open of the clipboard (`OpenClipboard` to `CloseClipboard`), so no other app's
//! copy comes between its steps:
//!
//! 1. `EmptyClipboard`, which sends the window `WM_DESTROYCLIPBOARD` ([`ClipboardStep::Lost`])
//!    when the clip before was ours, so the host's copy of that one is wiped;
//! 2. the host stores its copy of the new text. Stored before step 1, the new copy is the one
//!    wiped;
//! 3. `SetClipboardData` for each format;
//! 4. [`ownership`], then [`Clipboard::copied`] with it;
//! 5. for [`Copied::Refused`], `EmptyClipboard` again.
//!
//! When the open fails nothing was copied: the host calls neither [`Clipboard::copied`] nor
//! `App::confirm_copy`, and the clip that waits for its clear keeps waiting.

use framebind_host::clip_policy::{ClipOwnership, ClipPolicy};

#[cfg(test)]
mod tests;

pub(crate) const WM_RENDERFORMAT: u32 = 0x0305;
pub(crate) const WM_RENDERALLFORMATS: u32 = 0x0306;
pub(crate) const WM_DESTROYCLIPBOARD: u32 = 0x0307;

/// The clipboard format of UTF-16 text, the one format the host promises to render.
const CF_UNICODETEXT: usize = 13;

/// What Windows reports about the clipboard: the `owner` window (0 for none) and the `sequence`
/// number, read while the clipboard is open for the host (`opened`). `None` when it cannot be
/// read: another process holds the clipboard open, or the sequence number is 0, Windows' answer
/// to a process that may not read it.
///
/// `opened` is `OpenClipboard`'s answer, and for a [`ClipboardStep::RenderText`] it is true: the
/// app that pastes holds the clipboard open for the render, and the host makes no
/// `OpenClipboard` of its own there. At `WM_RENDERALLFORMATS` no app does, so there the host
/// opens the clipboard itself.
pub(crate) fn ownership(opened: bool, owner: isize, sequence: u32) -> Option<ClipOwnership> {
    (opened && sequence != 0).then(|| ClipOwnership {
        owner: window_token(owner),
        sequence: u64::from(sequence),
    })
}

/// A window handle as the policy's owner token.
const fn window_token(window: isize) -> u64 {
    window.cast_unsigned() as u64
}

/// Whether the host may keep a copy it just put on the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Copied {
    /// It stays, and a cut may delete its text.
    Kept,
    /// The host empties the clipboard in the same open and does not confirm the copy: it is
    /// sensitive, and no later clear could tell it from another app's.
    Refused,
}

/// What a clipboard message asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardStep {
    /// Another app pastes our sensitive clip: render its text now, then pass the new ownership
    /// to [`ClipPolicy::rendered`].
    RenderText,
    /// A format we did not promise, or a clip that is gone: render nothing.
    RenderNothing,
    /// The window is going with formats not rendered: render none of them, since a sensitive
    /// clip does not outlive the app, and clear the clip through [`ClipPolicy::exiting`].
    Close,
    /// The clipboard was emptied, by us or another app: wipe the host's copy.
    Lost,
}

/// The clipboard as the host's window knows it.
#[derive(Debug)]
pub(crate) struct Clipboard {
    window: u64,
    /// The clear's decisions and its deadline: the host calls it for its timer, core's clear
    /// request, the return to the front and the close, with [`ownership`]'s answer.
    pub(crate) policy: ClipPolicy,
}

impl Clipboard {
    /// The clipboard of the host's window `window`, with no clip of ours on it.
    pub(crate) const fn new(window: isize) -> Clipboard {
        Clipboard {
            window: window_token(window),
            policy: ClipPolicy::new(),
        }
    }

    /// The host put the copy `serial` on the clipboard at `now_ns`, and Windows then reported
    /// `report`, in the same open of the clipboard. Not called when the open failed. A sensitive copy is kept only when the report names our window: a clip recorded
    /// under another window's would be cleared while it is that app's.
    pub(crate) fn copied(
        &mut self,
        serial: u64,
        sensitive: bool,
        report: Option<ClipOwnership>,
        now_ns: i64,
    ) -> Copied {
        let ours = report.filter(|report| report.owner == self.window);
        match ours {
            Some(ours) => self.policy.copied(serial, sensitive, ours, now_ns),
            // The copy before it is gone from the clipboard either way.
            None => self.policy.replaced(),
        }
        if sensitive && ours.is_none() {
            Copied::Refused
        } else {
            Copied::Kept
        }
    }

    /// Decodes one clipboard message; `None` for any other. The message comes from inside the
    /// host's own `EmptyClipboard` too, so the host holds no borrow of this while it calls it.
    pub(crate) fn message(&mut self, msg: u32, wparam: usize) -> Option<ClipboardStep> {
        Some(match msg {
            WM_RENDERFORMAT if wparam == CF_UNICODETEXT && self.policy.is_pending() => {
                ClipboardStep::RenderText
            }
            WM_RENDERFORMAT => ClipboardStep::RenderNothing,
            WM_RENDERALLFORMATS => ClipboardStep::Close,
            WM_DESTROYCLIPBOARD => {
                self.policy.replaced();
                ClipboardStep::Lost
            }
            _ => return None,
        })
    }
}
