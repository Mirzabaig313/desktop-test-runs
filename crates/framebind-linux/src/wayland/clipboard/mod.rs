//! The Wayland clipboard (`docs/host-contract.md` §8): the copy, the clear of
//! a sensitive clip, the cut's confirmation and the paste, as decisions over plain numbers. The
//! shell carries them out with the Wayland objects (`client`, Linux only) through
//! [`ClipboardPort`].
//!
//! A copy is a `wl_data_source` that offers [`TEXT_TYPES`], and a sensitive one (a revealed
//! password) also [`PASSWORD_HINT_TYPE`] with the data `secret`, which KDE's Klipper reads as
//! "keep it out of the history". It is set as the selection with the serial of the last press
//! of a key, a button or a finger; when the seat has had no press, the copy is refused and its
//! text wiped. The host
//! holds the copy's text, the one copy of it, until another client's copy cancels the source,
//! the host's next copy replaces it, the clear withdraws it or the host ends; each wipes it.
//!
//! A clip is ours while our source has not been cancelled: [`ClipOwnership`]'s owner is the
//! source's number and its sequence 0, and the owner can always be read, so the policy never
//! keeps a clip due. The clear destroys the source. The protocol's text says only "destroy the
//! data source"; KWin, wlroots and Smithay then unset the selection (read in their sources,
//! 2026-12-27).
//!
//! **A compositor that keeps a copy.** Mutter, GNOME's compositor, reads the text of every new
//! clip at once and offers that copy when the clip's source goes, whatever the hint says; so does
//! Weston. A destroyed source clears nothing there. [`keeps_clips`] tells such a compositor by its
//! globals, and [`ClipKeeping`] is what comes of it: a sensitive copy is refused, as on the Mac,
//! unless the app accepts what the desktop keeps
//! (`AppConfig::accept_secret_copies_the_desktop_keeps`). Then the clear has two steps:
//!
//! 1. Our copy of the text is wiped and the source stays, with nothing to give. While it is the
//!    selection, every paste asks it, not the compositor's copy, so nobody can paste the secret.
//! 2. A source with no text type takes the selection, which makes the compositor drop its copy. It
//!    takes that only from the client with the keyboard's focus and with a serial newer than the
//!    copy's, and says nothing when it refuses. So the clear is owed until our source is cancelled,
//!    and tried again each time the keyboard comes to the window. Another client's copy cancels our
//!    source too, and then nothing is owed: its clip is never touched.
//!
//! When the host ends without the focus, step 2 cannot be, and the compositor offers its copy
//! again.
//!
//! `set_selection` has no answer. A cut deletes its text when the compositor's first selection
//! event after the copy names an offer of exactly our types while our source stands: the
//! compositor sends one to a client with the keyboard's focus when the selection changes. Any
//! other first event ends the wait, and with none (no focus, or a compositor that ignored a stale
//! serial) the cut's text stays. A compositor that does not send it to the client that set the
//! selection confirms no cut (unchecked: a check for GNOME and KDE in the VM). Two copies in
//! quick succession are a limit: the selection event of the first, read after the second was
//! sent, can confirm the second cut, whose own `set_selection` may then still be ignored.
//!
//! A paste's read takes time on its own thread: its text goes into the field that had the focus
//! when the app asked for the paste, and is refused when the focus moved since.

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

/// UTF-8 text by its MIME type.
const UTF8_TYPE: &str = "text/plain;charset=utf-8";
/// UTF-8 text by the X11 name the toolkits also offer on Wayland.
const UTF8_STRING_TYPE: &str = "UTF8_STRING";
/// Text with no charset named; it is read as UTF-8, strictly.
const PLAIN_TYPE: &str = "text/plain";
/// The text types a copy offers, the one a paste asks for first.
#[cfg(test)]
pub(crate) const TEXT_TYPES: [&str; 3] = [UTF8_TYPE, UTF8_STRING_TYPE, PLAIN_TYPE];
/// The type of a sensitive copy that asks clipboard managers to keep it out of their history.
pub(crate) const PASSWORD_HINT_TYPE: &str = "x-kde-passwordManagerHint";
/// What the hint's type sends.
pub(crate) const PASSWORD_HINT_DATA: &[u8] = b"secret";

/// The global of GTK's private protocol, which Mutter and its forks have.
const GTK_SHELL: &str = "gtk_shell1";
/// The global of server-side decorations, which no Mutter has.
const DECORATION_MANAGER: &str = "zxdg_decoration_manager_v1";

/// Whether the compositor with the globals `interfaces` keeps a copy of each clip and offers it
/// once the clip's source is gone (module docs).
///
/// The answer is no only for a compositor known to be another kind: it decorates windows, which
/// Mutter refuses to (42.0 to 49.0 and its main branch; Muffin, Cinnamon's fork, neither), and has
/// not GTK's protocol, which all of these have. Any other counts as one that keeps clips, Weston
/// among them, which does. Wayfire and Phosh's compositor have both globals and would clear the
/// clip: the copy is refused there for nothing.
pub(crate) fn keeps_clips<'a>(interfaces: impl Iterator<Item = &'a str>) -> bool {
    let (mut has_gtk_shell, mut decorates) = (false, false);
    for interface in interfaces {
        has_gtk_shell |= interface == GTK_SHELL;
        decorates |= interface == DECORATION_MANAGER;
    }
    has_gtk_shell || !decorates
}

/// What the compositor does with a clip whose source is gone, and what the app says to that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClipKeeping {
    /// The clip is gone with its source.
    #[default]
    Nothing,
    /// The compositor offers a copy of its own, so a sensitive copy is refused.
    Refused,
    /// It does, and the app accepts that.
    Accepted,
}

impl ClipKeeping {
    /// For a compositor that `keeps` clips or not, and an app that `accepts` it or not.
    pub(crate) const fn of(keeps: bool, accepts: bool) -> ClipKeeping {
        match (keeps, accepts) {
            (false, _) => ClipKeeping::Nothing,
            (true, false) => ClipKeeping::Refused,
            (true, true) => ClipKeeping::Accepted,
        }
    }

    /// Whether the host takes a sensitive copy.
    pub(crate) fn takes_secrets(self) -> bool {
        self != ClipKeeping::Refused
    }
}

/// The types an offer or a source has, one bit each, from the strings the compositor sends.
/// The strings themselves are not kept: any type that is none of ours sets [`Kinds::OTHER`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kinds(u8);

impl Kinds {
    const UTF8: u8 = 1;
    const UTF8_STRING: u8 = 1 << 1;
    const PLAIN: u8 = 1 << 2;
    const HINT: u8 = 1 << 3;
    const OTHER: u8 = 1 << 4;
    const TEXT: u8 = Kinds::UTF8 | Kinds::UTF8_STRING | Kinds::PLAIN;

    /// No type.
    pub(crate) const NONE: Kinds = Kinds(0);
    /// What a source offers that only takes another clip's place: no text, so nobody can paste it
    /// and no compositor keeps it.
    pub(crate) const BLANK: Kinds = Kinds(Kinds::HINT);

    /// The kind of one type string, compared byte for byte.
    pub(crate) fn of(mime_type: &str) -> Kinds {
        Kinds(match mime_type {
            UTF8_TYPE => Kinds::UTF8,
            UTF8_STRING_TYPE => Kinds::UTF8_STRING,
            PLAIN_TYPE => Kinds::PLAIN,
            PASSWORD_HINT_TYPE => Kinds::HINT,
            _ => Kinds::OTHER,
        })
    }

    /// These kinds and `other`'s.
    #[cfg(test)]
    pub(crate) const fn with(self, other: Kinds) -> Kinds {
        Kinds(self.0 | other.0)
    }

    /// What a copy's source offers: the text types, and the hint for a sensitive one.
    pub(crate) const fn offered(sensitive: bool) -> Kinds {
        Kinds(Kinds::TEXT | if sensitive { Kinds::HINT } else { 0 })
    }

    /// The type strings of these kinds that are ours, in [`TEXT_TYPES`]' order, the hint last.
    pub(crate) fn types(self) -> impl Iterator<Item = &'static str> {
        let bits = [Kinds::UTF8, Kinds::UTF8_STRING, Kinds::PLAIN, Kinds::HINT];
        let names = [UTF8_TYPE, UTF8_STRING_TYPE, PLAIN_TYPE, PASSWORD_HINT_TYPE];
        bits.into_iter()
            .zip(names)
            .filter(move |(bit, _)| self.0 & bit != 0)
            .map(|(_, name)| name)
    }

    /// The text type a paste asks for: the first of [`TEXT_TYPES`] these kinds have.
    pub(crate) fn text_type(self) -> Option<&'static str> {
        self.types().find(|name| *name != PASSWORD_HINT_TYPE)
    }

    /// The kinds as one byte, for an atomic of an offer's user data.
    pub(crate) const fn bits(self) -> u8 {
        self.0
    }

    /// The kinds of [`Kinds::bits`]' byte.
    pub(crate) const fn from_bits(bits: u8) -> Kinds {
        Kinds(bits)
    }
}

/// What the shell's Wayland objects do for the clipboard. Each source is named by the number the
/// clipboard gives it.
pub(crate) trait ClipboardPort {
    /// Makes the data source `source` offering `kinds`' types and sets it as the selection with
    /// the press serial `serial`. False when the compositor has no data device for the seat.
    fn offer(&mut self, source: u64, kinds: Kinds, serial: u32) -> bool;
    /// Destroys the data source `source`.
    fn withdraw(&mut self, source: u64);
    /// Starts reading the selection's text on the `clip-reader` thread. False when there is
    /// nothing to read (no selection, or one with no text type) or the read cannot start.
    fn read(&mut self) -> bool;
}

/// What a data source sends for a type asked of it.
#[derive(Clone)]
pub(crate) enum Payload {
    /// The copy's text, shared with the thread that sends it; wiped when the last holder drops.
    Text(Arc<Zeroizing<Vec<u8>>>),
    /// [`PASSWORD_HINT_DATA`].
    Hint,
}

impl Payload {
    /// The bytes it sends.
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Payload::Text(text) => text,
            Payload::Hint => PASSWORD_HINT_DATA,
        }
    }
}

/// A copy the app asked for, until the shell offers it.
struct CopyRequest {
    text: Zeroizing<Vec<u8>>,
    sensitive: bool,
    serial: u64,
}

/// The requests taken since the shell last carried them out: the last of each kind. A newer copy
/// replaces an older one, whose text is wiped (only the last would stay on the clipboard).
#[derive(Default)]
struct Requests {
    copy: Option<CopyRequest>,
    clear: Option<u64>,
    /// A paste was asked for, into the element that had the focus then.
    paste: Option<Option<ElementId>>,
}

/// Our clip, offered by our data source until it is cancelled or withdrawn.
struct Held {
    source: u64,
    /// `None` once the clip was cleared and the compositor may still have a copy of its own: the
    /// source stands and gives nothing.
    text: Option<Arc<Zeroizing<Vec<u8>>>>,
    sensitive: bool,
    /// The copy's serial, for the cut's confirmation.
    serial: u64,
    /// No selection event came since the copy: the first decides its confirmation.
    awaits_selection: bool,
}

/// The host's clipboard: the requests the app queued, our clip, the clear's policy and its
/// timer. UI thread only. It has no `Debug`: it holds clipboard text.
#[derive(Default)]
pub(crate) struct Clipboard {
    requests: Requests,
    held: Option<Held>,
    policy: ClipPolicy,
    /// The number of the last source made; the first is 1, so 0 is no source.
    last_source: u64,
    /// A paste's read runs, for the element that had the focus when it was asked for; a second
    /// paste is refused until it ends.
    reading: Option<Option<ElementId>>,
    /// The deadline the clear's timer is set to, on the clipboard's clock.
    armed: Option<i64>,
    /// What the compositor does with a clip whose source is gone.
    keeping: ClipKeeping,
    /// A clear that is owed is tried at the next step: the clip was just cleared, or the keyboard
    /// came to the window.
    try_owed_clear: bool,
    /// The last source that was to take our cleared clip's place.
    blank: Option<u64>,
}

impl Clipboard {
    /// What the compositor does with a clip whose source is gone; the shell says it once, before
    /// the first frame.
    pub(crate) fn set_keeping(&mut self, keeping: ClipKeeping) {
        self.keeping = keeping;
    }

    /// Keeps `request` when it is the clipboard's, and hands any other back (a copy's text never
    /// is among them: the clipboard keeps every copy). A paste is for `focused`, the element that
    /// has the focus as the app asks for it. A sensitive copy that is refused
    /// ([`ClipKeeping::Refused`]) is wiped here, and its clear finds nothing pending. The shell's
    /// one pass over the app's requests (`crate::shell_input`) hands it each one the text input did
    /// not take. No heap operation.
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

    /// Carries out the requests taken, at `now_ns` on the clipboard's clock: the clear, then the
    /// copy, with `press`, the serial of the seat's last press, then the paste's read.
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

    /// Offers `copy` as the selection with the press serial `press`. A copy refused (no press,
    /// as the protocol asks for one, or no data device) changes nothing: the clip before it
    /// stays, with its clear, and the copy's text is wiped.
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

    /// The number of a new source.
    fn next_source(&mut self) -> u64 {
        self.last_source = self.last_source.wrapping_add(1).max(1);
        self.last_source
    }

    /// The compositor named a new selection, an offer with `kinds`, or none. The first event
    /// after our copy decides: it returns the copy's serial to confirm (`HostCore::copied`) when
    /// the offer has exactly our types, and nothing otherwise, now or later.
    pub(crate) fn selection(&mut self, kinds: Option<Kinds>) -> Option<u64> {
        let held = self.held.as_mut()?;
        if !std::mem::take(&mut held.awaits_selection) {
            return None;
        }
        (kinds == Some(Kinds::offered(held.sensitive))).then_some(held.serial)
    }

    /// Our data source `source` was cancelled: another client took the selection. When it was
    /// our clip, the clip is dropped and its text wiped (once no send holds it), and its clear
    /// waits no more, nor is one owed.
    pub(crate) fn cancelled(&mut self, source: u64) {
        if self.blank == Some(source) {
            self.blank = None;
        }
        if self.held.as_ref().is_some_and(|held| held.source == source) {
            self.held = None;
            self.policy.replaced();
        }
    }

    /// What our data source `source` sends for a type of `asked` kinds; `None` for a source that
    /// is not our clip's, for a type it does not offer and for the text of a clip that was cleared.
    pub(crate) fn payload(&self, source: u64, asked: Kinds) -> Option<Payload> {
        let held = self.held.as_ref().filter(|held| held.source == source)?;
        match asked.0 {
            Kinds::HINT if held.sensitive => Some(Payload::Hint),
            Kinds::UTF8 | Kinds::UTF8_STRING | Kinds::PLAIN => held.text.clone().map(Payload::Text),
            _ => None,
        }
    }

    /// The clear's timer fired at `now_ns`.
    pub(crate) fn expired(&mut self, port: &mut dyn ClipboardPort, now_ns: i64) {
        self.armed = None;
        let decision = self.policy.expired(now_ns, Some(self.ownership()));
        self.decided(decision, port);
    }

    /// The keyboard came to the window: a clear that is owed is tried again.
    pub(crate) fn focus_came(&mut self) {
        self.try_owed_clear = true;
    }

    /// Tries a clear that is owed, once for each time there is a reason to: a source with no text
    /// takes the selection from our cleared one, with `serial`, the newest the seat has. Whether
    /// the compositor let it is known when it cancels ours ([`Clipboard::cancelled`]).
    pub(crate) fn clear_owed(&mut self, port: &mut dyn ClipboardPort, serial: Option<u32>) {
        if std::mem::take(&mut self.try_owed_clear)
            && self.is_clear_owed()
            && let Some(serial) = serial
        {
            self.offer_blank(port, serial);
        }
    }

    /// The host is closing, while its window still stands, with `serial`, the newest the seat has:
    /// a sensitive clip still ours is withdrawn, and the text of any clip is wiped (the compositor
    /// drops our sources with the connection). True when a compositor that keeps clips was asked to
    /// drop its copy: it has to read that before the connection ends.
    pub(crate) fn exiting(&mut self, port: &mut dyn ClipboardPort, serial: Option<u32>) -> bool {
        let decision = self.policy.exiting(Some(self.ownership()));
        self.decided(decision, port);
        let mut asked = false;
        if self.is_clear_owed()
            && let Some(serial) = serial
        {
            // The compositor ignores a serial that is no newer than the copy's while our source
            // stands, and no answer can be waited for: so once with it, and once without.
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

    /// The clear's timer cannot be set: a sensitive clip still ours is withdrawn now rather than
    /// left without its clear.
    pub(crate) fn clear_now(&mut self, port: &mut dyn ClipboardPort) {
        if self.policy.is_pending() {
            let decision = self.policy.exiting(Some(self.ownership()));
            self.decided(decision, port);
        }
    }

    /// The paste's read ended, with `focused` the element that has the focus now. True when its
    /// text may go to the app: the focus is where it was when the paste was asked for.
    pub(crate) fn read_ended(&mut self, focused: Option<ElementId>) -> bool {
        self.reading.take() == Some(focused)
    }

    /// What the clear's timer does now, at `now_ns`; `None` when it stays as it is. The shell asks
    /// after every step.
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

    /// The clipboard as the policy compares it: our source's number while it stands, else 0.
    fn ownership(&self) -> ClipOwnership {
        ClipOwnership {
            owner: self.held.as_ref().map_or(0, |held| held.source),
            sequence: 0,
        }
    }

    /// Carries out a clear decision: our clip's text is wiped and its source destroyed, which
    /// stays where the compositor keeps a copy of its own (module docs).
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

    /// Whether our clip was cleared and the compositor may still have a copy of it.
    fn is_clear_owed(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.text.is_none())
    }

    /// Offers a source with no text as the selection with `serial`, in place of an earlier one
    /// the compositor did not take.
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
