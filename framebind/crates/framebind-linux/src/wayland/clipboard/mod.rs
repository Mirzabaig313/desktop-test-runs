//! The clipboard's decisions. `client` carries them out through [`ClipboardPort`].
//!
//! **Copy.** A copy needs the serial of a press, and is refused without one. A sensitive copy also
//! offers [`PASSWORD_HINT_TYPE`], which keeps it out of the history of KDE's Klipper. The host
//! holds the text until the clip is replaced or cleared, then wipes it. A clear destroys the data
//! source, and KWin, wlroots and Smithay then unset the selection.
//!
//! **Compositors that keep a copy.** Mutter (GNOME) and Weston read every new clip at once and
//! offer their copy when its source is gone. There a sensitive copy is refused, unless the app sets
//! `AppConfig::accept_secret_copies_the_desktop_keeps`. In that case a clear takes two steps:
//!
//! 1. Our text is wiped but the source stays, with nothing to give. Pastes still ask that source,
//!    so nobody gets the secret.
//! 2. An empty source takes the selection, which makes the compositor drop its copy. It allows that
//!    only to the client with the keyboard's focus and with a serial newer than the copy's, and
//!    does not report a refusal. So the clear is owed until our source is cancelled, and tried
//!    again at each focus.
//!
//! If the app ends without the focus, step 2 is not possible and the compositor offers its copy
//! again.
//!
//! **Cut.** `set_selection` has no answer. A cut deletes its text only once the first selection
//! event after the copy names an offer with exactly our types. If two copies follow each other
//! quickly, the event of the first can confirm the second. Not checked on GNOME and KDE.
//!
//! **Paste.** The text goes into the field that had the focus when the paste was asked for, and is
//! refused if the focus moved.

use std::sync::Arc;

use framebind_core::image::Zeroizing;
use framebind_core::{ElementId, PlatformRequest};
use framebind_host::clip_policy::{ClipDecision, ClipOwnership, ClipPolicy};

use crate::event_loop::TimerSetting;

#[cfg(target_os = "linux")]
pub(crate) mod client;
pub(crate) mod reader;
pub(crate) mod writer;

#[cfg(test)]
mod tests;

const UTF8_TYPE: &str = "text/plain;charset=utf-8";
/// The X11 name for UTF-8 text, which toolkits also offer on Wayland.
const UTF8_STRING_TYPE: &str = "UTF8_STRING";
/// Without a charset. Read as strict UTF-8.
const PLAIN_TYPE: &str = "text/plain";
/// In the order a paste prefers them.
#[cfg(test)]
pub(crate) const TEXT_TYPES: [&str; 3] = [UTF8_TYPE, UTF8_STRING_TYPE, PLAIN_TYPE];
/// Asks clipboard managers to keep a clip out of their history.
pub(crate) const PASSWORD_HINT_TYPE: &str = "x-kde-passwordManagerHint";
pub(crate) const PASSWORD_HINT_DATA: &[u8] = b"secret";

/// GTK's private protocol, which Mutter and its forks have.
const GTK_SHELL: &str = "gtk_shell1";
/// Server-side decorations, which Mutter does not have.
const DECORATION_MANAGER: &str = "zxdg_decoration_manager_v1";

/// Whether the compositor keeps a copy of each clip, guessed from its globals.
///
/// False only for a compositor that offers server-side decorations, which Mutter (42 to 49) and
/// Cinnamon's Muffin do not, and that lacks GTK's protocol, which both have. Weston counts as one
/// that keeps clips and does. Wayfire and Phosh have both globals, so sensitive copies are refused
/// there without need.
pub(crate) fn keeps_clips<'a>(interfaces: impl Iterator<Item = &'a str>) -> bool {
    let (mut has_gtk_shell, mut decorates) = (false, false);
    for interface in interfaces {
        has_gtk_shell |= interface == GTK_SHELL;
        decorates |= interface == DECORATION_MANAGER;
    }
    has_gtk_shell || !decorates
}

/// Whether the compositor keeps clips, and whether the app accepts that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClipKeeping {
    /// A clip goes away with its source.
    #[default]
    Nothing,
    /// The compositor keeps clips, so sensitive copies are refused.
    Refused,
    /// The compositor keeps clips, and the app accepts that.
    Accepted,
}

impl ClipKeeping {
    pub(crate) const fn of(keeps: bool, accepts: bool) -> ClipKeeping {
        match (keeps, accepts) {
            (false, _) => ClipKeeping::Nothing,
            (true, false) => ClipKeeping::Refused,
            (true, true) => ClipKeeping::Accepted,
        }
    }

    /// Whether sensitive copies are allowed.
    pub(crate) fn takes_secrets(self) -> bool {
        self != ClipKeeping::Refused
    }
}

/// The types of an offer or a source, one bit each. An unknown type sets [`Kinds::OTHER`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kinds(u8);

impl Kinds {
    const UTF8: u8 = 1;
    const UTF8_STRING: u8 = 1 << 1;
    const PLAIN: u8 = 1 << 2;
    const HINT: u8 = 1 << 3;
    const OTHER: u8 = 1 << 4;
    const TEXT: u8 = Kinds::UTF8 | Kinds::UTF8_STRING | Kinds::PLAIN;

    pub(crate) const NONE: Kinds = Kinds(0);
    /// For a source that only replaces another clip. It has no text, so there is nothing to paste
    /// or keep.
    pub(crate) const BLANK: Kinds = Kinds(Kinds::HINT);

    pub(crate) fn of(mime_type: &str) -> Kinds {
        Kinds(match mime_type {
            UTF8_TYPE => Kinds::UTF8,
            UTF8_STRING_TYPE => Kinds::UTF8_STRING,
            PLAIN_TYPE => Kinds::PLAIN,
            PASSWORD_HINT_TYPE => Kinds::HINT,
            _ => Kinds::OTHER,
        })
    }

    #[cfg(test)]
    pub(crate) const fn with(self, other: Kinds) -> Kinds {
        Kinds(self.0 | other.0)
    }

    /// The types a copy offers.
    pub(crate) const fn offered(sensitive: bool) -> Kinds {
        Kinds(Kinds::TEXT | if sensitive { Kinds::HINT } else { 0 })
    }

    /// The names of our own types, text first.
    pub(crate) fn types(self) -> impl Iterator<Item = &'static str> {
        let bits = [Kinds::UTF8, Kinds::UTF8_STRING, Kinds::PLAIN, Kinds::HINT];
        let names = [UTF8_TYPE, UTF8_STRING_TYPE, PLAIN_TYPE, PASSWORD_HINT_TYPE];
        bits.into_iter()
            .zip(names)
            .filter(move |(bit, _)| self.0 & bit != 0)
            .map(|(_, name)| name)
    }

    /// The text type a paste asks for.
    pub(crate) fn text_type(self) -> Option<&'static str> {
        self.types().find(|name| *name != PASSWORD_HINT_TYPE)
    }

    pub(crate) const fn bits(self) -> u8 {
        self.0
    }

    pub(crate) const fn from_bits(bits: u8) -> Kinds {
        Kinds(bits)
    }
}

/// What the clipboard needs from the Wayland objects. Sources are identified by number.
pub(crate) trait ClipboardPort {
    /// Creates a source and makes it the selection with the press serial `serial`. False if the
    /// seat has no data device.
    fn offer(&mut self, source: u64, kinds: Kinds, serial: u32) -> bool;
    /// Destroys the source.
    fn withdraw(&mut self, source: u64);
    /// Starts reading the selection's text. False if there is none or the read cannot start.
    fn read(&mut self) -> bool;
}

/// What a source sends for a requested type.
#[derive(Clone)]
pub(crate) enum Payload {
    /// Shared with the sending thread. Wiped when the last holder drops it.
    Text(Arc<Zeroizing<Vec<u8>>>),
    /// [`PASSWORD_HINT_DATA`].
    Hint,
}

impl Payload {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Payload::Text(text) => text,
            Payload::Hint => PASSWORD_HINT_DATA,
        }
    }
}

/// A copy that has not been offered yet.
struct CopyRequest {
    text: Zeroizing<Vec<u8>>,
    sensitive: bool,
    serial: u64,
}

/// The last request of each kind since the shell carried them out. A newer copy replaces an older
/// one, whose text is wiped.
#[derive(Default)]
struct Requests {
    copy: Option<CopyRequest>,
    clear: Option<u64>,
    /// The inner value is the element that had the focus at the time.
    paste: Option<Option<ElementId>>,
}

/// Our clip.
struct Held {
    source: u64,
    /// `None` once it was cleared but the compositor may still have a copy.
    text: Option<Arc<Zeroizing<Vec<u8>>>>,
    sensitive: bool,
    /// For the cut's confirmation.
    serial: u64,
    /// No selection event came since the copy.
    awaits_selection: bool,
}

/// The host's clipboard. UI thread only. No `Debug`, because it holds clipboard text.
#[derive(Default)]
pub(crate) struct Clipboard {
    requests: Requests,
    held: Option<Held>,
    policy: ClipPolicy,
    /// The number of the last source. Starts at 1, so 0 means no source.
    last_source: u64,
    /// Set while a paste is read, with the element that had the focus. Another paste is refused
    /// meanwhile.
    reading: Option<Option<ElementId>>,
    /// The timer's deadline on the clipboard's clock.
    armed: Option<i64>,
    keeping: ClipKeeping,
    /// Try an owed clear at the next step, because the clip was just cleared or the window got the
    /// focus.
    try_owed_clear: bool,
    /// The last empty source that was offered to replace a cleared clip.
    blank: Option<u64>,
}

impl Clipboard {
    /// Must be called before the first frame.
    pub(crate) fn set_keeping(&mut self, keeping: ClipKeeping) {
        self.keeping = keeping;
    }

    /// Takes a request for the clipboard and returns any other. `focused` is the element a paste is
    /// for. A sensitive copy that must be refused is wiped here.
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
                let text = Zeroizing::new(text.into_bytes());
                if !sensitive || self.keeping.takes_secrets() {
                    self.requests.copy = Some(CopyRequest {
                        text,
                        sensitive,
                        serial,
                    });
                }
            }
            PlatformRequest::ClearClipboard { serial } => self.requests.clear = Some(serial),
            PlatformRequest::Paste => self.requests.paste = Some(focused),
            other => return Some(other),
        }
        None
    }

    /// Carries out the requests: the clear, then the copy, then the paste. `press` is the serial of
    /// the last press.
    pub(crate) fn carry_out(
        &mut self,
        port: &mut dyn ClipboardPort,
        press: Option<u32>,
        now_ns: i64,
    ) {
        if let Some(serial) = self.requests.clear.take() {
            let decision = self.policy.clear_requested(serial, Some(self.ownership()));
            self.decided(decision, port);
        }
        if let Some(copy) = self.requests.copy.take() {
            self.offer(copy, port, press, now_ns);
        }
        if let Some(target) = self.requests.paste.take()
            && self.reading.is_none()
            && port.read()
        {
            self.reading = Some(target);
        }
    }

    /// Makes `copy` the selection. If it is refused, the clip before it stays and the copy's text
    /// is wiped.
    fn offer(
        &mut self,
        copy: CopyRequest,
        port: &mut dyn ClipboardPort,
        press: Option<u32>,
        now_ns: i64,
    ) {
        let Some(serial) = press else {
            return;
        };
        let source = self.next_source();
        if !port.offer(source, Kinds::offered(copy.sensitive), serial) {
            return;
        }
        let held = Held {
            source,
            text: Some(Arc::new(copy.text)),
            sensitive: copy.sensitive,
            serial: copy.serial,
            awaits_selection: true,
        };
        if let Some(before) = self.held.replace(held) {
            port.withdraw(before.source);
        }
        self.policy
            .copied(copy.serial, copy.sensitive, self.ownership(), now_ns);
    }

    fn next_source(&mut self) -> u64 {
        self.last_source = self.last_source.wrapping_add(1).max(1);
        self.last_source
    }

    /// Handles a new selection. Returns the serial of our copy if the first event after it shows
    /// exactly our types.
    pub(crate) fn selection(&mut self, kinds: Option<Kinds>) -> Option<u64> {
        let held = self.held.as_mut()?;
        if !std::mem::take(&mut held.awaits_selection) {
            return None;
        }
        (kinds == Some(Kinds::offered(held.sensitive))).then_some(held.serial)
    }

    /// Another client took the selection. If the source was our clip's, its text is wiped and no
    /// clear is owed any more.
    pub(crate) fn cancelled(&mut self, source: u64) {
        if self.blank == Some(source) {
            self.blank = None;
        }
        if self.held.as_ref().is_some_and(|held| held.source == source) {
            self.held = None;
            self.policy.replaced();
        }
    }

    /// What `source` sends for the type `asked`. `None` if it is not our clip's source, does not
    /// offer the type or was cleared.
    pub(crate) fn payload(&self, source: u64, asked: Kinds) -> Option<Payload> {
        let held = self.held.as_ref().filter(|held| held.source == source)?;
        match asked.0 {
            Kinds::HINT if held.sensitive => Some(Payload::Hint),
            Kinds::UTF8 | Kinds::UTF8_STRING | Kinds::PLAIN => held.text.clone().map(Payload::Text),
            _ => None,
        }
    }

    /// The clear's timer fired.
    pub(crate) fn expired(&mut self, port: &mut dyn ClipboardPort, now_ns: i64) {
        self.armed = None;
        let decision = self.policy.expired(now_ns, Some(self.ownership()));
        self.decided(decision, port);
    }

    /// The window got the keyboard, so an owed clear can be tried again.
    pub(crate) fn focus_came(&mut self) {
        self.try_owed_clear = true;
    }

    /// Tries an owed clear by offering an empty source with `serial`. If the compositor accepts it,
    /// our source is cancelled ([`Clipboard::cancelled`]).
    pub(crate) fn clear_owed(&mut self, port: &mut dyn ClipboardPort, serial: Option<u32>) {
        if std::mem::take(&mut self.try_owed_clear)
            && self.is_clear_owed()
            && let Some(serial) = serial
        {
            self.offer_blank(port, serial);
        }
    }

    /// Clears a sensitive clip and wipes all text at the close. True if a compositor that keeps
    /// clips was asked to drop its copy, which it must read before the connection ends.
    pub(crate) fn exiting(&mut self, port: &mut dyn ClipboardPort, serial: Option<u32>) -> bool {
        let decision = self.policy.exiting(Some(self.ownership()));
        self.decided(decision, port);
        let mut asked = false;
        if self.is_clear_owed()
            && let Some(serial) = serial
        {
            // While our source is there the compositor ignores a serial that is not newer than the
            // copy's, and there is no time to wait for an answer. So try once with our source and
            // once without.
            self.offer_blank(port, serial);
            if let Some(held) = self.held.take() {
                port.withdraw(held.source);
            }
            let source = self.next_source();
            asked = port.offer(source, Kinds::BLANK, serial);
        }
        self.requests = Requests::default();
        self.held = None;
        asked
    }

    /// Clears a sensitive clip at once, for when its timer cannot be set.
    pub(crate) fn clear_now(&mut self, port: &mut dyn ClipboardPort) {
        if self.policy.is_pending() {
            let decision = self.policy.exiting(Some(self.ownership()));
            self.decided(decision, port);
        }
    }

    /// The paste's read ended. True if the focus has not moved since the paste was asked for.
    pub(crate) fn read_ended(&mut self, focused: Option<ElementId>) -> bool {
        self.reading.take() == Some(focused)
    }

    /// The new setting of the clear's timer, if it changed.
    pub(crate) fn timer_change(&mut self, now_ns: i64) -> Option<TimerSetting> {
        let wanted = self.policy.deadline_ns();
        if wanted == self.armed {
            return None;
        }
        self.armed = wanted;
        Some(match wanted {
            Some(deadline_ns) => TimerSetting::after_ns(deadline_ns.saturating_sub(now_ns)),
            None => TimerSetting::Cancel,
        })
    }

    /// Our source's number identifies the clip for the policy. It can always be read.
    fn ownership(&self) -> ClipOwnership {
        ClipOwnership {
            owner: self.held.as_ref().map_or(0, |held| held.source),
            sequence: 0,
        }
    }

    /// Wipes the clip's text and destroys its source, unless the compositor keeps clips. Then the
    /// source stays.
    fn decided(&mut self, decision: ClipDecision, port: &mut dyn ClipboardPort) {
        if decision != ClipDecision::Clear {
            return;
        }
        if self.keeping == ClipKeeping::Accepted {
            if let Some(held) = &mut self.held {
                held.text = None;
                self.try_owed_clear = true;
            }
        } else if let Some(held) = self.held.take() {
            port.withdraw(held.source);
        }
    }

    /// Whether the compositor may still have a copy of a cleared clip.
    fn is_clear_owed(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.text.is_none())
    }

    /// Offers an empty source, in place of an earlier one the compositor did not accept.
    fn offer_blank(&mut self, port: &mut dyn ClipboardPort, serial: u32) {
        if let Some(refused) = self.blank.take() {
            port.withdraw(refused);
        }
        let source = self.next_source();
        if port.offer(source, Kinds::BLANK, serial) {
            self.blank = Some(source);
        }
    }
}
