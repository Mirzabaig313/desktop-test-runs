//! What the notification area is given, decided apart from Windows: which system gets a balloon,
//! what a balloon holds, how a text fits its field, what the taskbar's bar shows, whether an icon
//! is gone, and which window is the app's.

use framebind_plugin_live_update::Progress;
use framebind_plugin_live_update::platform::PostedLockScreen;

/// The first build of Windows 11.
const FIRST_BUILD_WITH_BALLOONS: u32 = 22_000;

/// Whether this Windows raises balloons, by the text its registry has as `CurrentBuildNumber`.
///
/// On Windows 10 a balloon stays in the Notification Center until the user dismisses it, and
/// Microsoft names no call that takes it from there; on Windows 11 one that was shown does not
/// outlast its banner (the `Shell_NotifyIconW` page). So a build that is older, missing or unreadable raises none: a
/// text that outlives its live update's end is worse than a first show that is easy to miss.
pub(crate) fn raises_balloons(build: Option<&[u16]>) -> bool {
    let build = build.and_then(|units| String::from_utf16(units).ok());
    let build = build.filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()));
    build
        .and_then(|text| text.parse().ok())
        .is_some_and(|build: u32| build >= FIRST_BUILD_WITH_BALLOONS)
}

/// The one line of a first show's balloon: the public title, else the app's name; `None` where the
/// mode has no balloon, or there is neither. A mode this crate does not know is hidden.
///
/// **Never the title or the text,** also at `Shown`: with "do not disturb" on, Windows 11 sends
/// notifications to its notification center without a banner, and nobody has checked yet that a
/// balloon's text leaves it with the icon.
pub(crate) fn balloon_text<'a>(
    mode: PostedLockScreen<'a>,
    app_name: Option<&'a str>,
) -> Option<&'a str> {
    let text = match mode {
        PostedLockScreen::ShownUnlessUserHidesContent { public_title } => public_title.or(app_name),
        PostedLockScreen::Shown => app_name,
        _ => None,
    };
    text.filter(|text| !text.is_empty())
}

/// Puts `text` in `field` as UTF-16, cut between two characters where it is too long. The rest of
/// the field is zeros, its last unit always, so the text ends in a NUL.
pub(crate) fn fill(field: &mut [u16], text: &str) {
    field.fill(0);
    let room = field.len().saturating_sub(1);
    let mut end = 0;
    for character in text.chars() {
        let next = end + character.len_utf16();
        if next > room {
            return;
        }
        character.encode_utf16(&mut field[end..next]);
        end = next;
    }
}

/// What the bar of the taskbar's button shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bar {
    None,
    Indeterminate,
    /// `value` of `max`, which is 1 or more.
    At {
        value: u64,
        max: u64,
    },
}

impl Bar {
    /// A journey is its value of its segments' sum. A form this crate does not know shows none.
    pub(crate) fn of(progress: &Progress) -> Bar {
        let at = |value: u32, max: u64| Bar::At {
            value: value.into(),
            max,
        };
        match progress {
            Progress::Indeterminate => Bar::Indeterminate,
            Progress::Determinate { value, max } => at(*value, (*max).into()),
            Progress::Journey {
                value, segments, ..
            } => {
                let lengths = segments.iter().map(|segment| u64::from(segment.length));
                at(*value, lengths.sum())
            }
            _ => Bar::None,
        }
    }
}

/// Why the notification area did not do as asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The shell said no, or there is none. The icon to change or to delete is not there, the one to
    /// add is, or the shell refuses for a moment what it could do: the answer is the same.
    Refused,
    /// The shell did not answer. It may do as asked later.
    NoAnswer,
}

/// The shell's own window, asked after a call failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Taskbar {
    /// There is none, so no icon either.
    Missing,
    Answers,
    Silent,
}

/// `ERROR_TIMEOUT` (`winerror.h`).
pub(crate) const TIMED_OUT: u32 = 1_460;

/// What a failed call of the notification area means. The call sends the shell's window a message
/// with a time limit, and its page does not say what it leaves as the last error, which
/// `SendMessageTimeoutW` does not always set. So the shell is asked too: one that does not answer
/// now may not have answered then.
pub(crate) fn refusal(last_error: u32, taskbar: Taskbar) -> Refusal {
    match taskbar {
        Taskbar::Missing => Refusal::Refused,
        Taskbar::Answers if last_error != TIMED_OUT => Refusal::Refused,
        Taskbar::Answers | Taskbar::Silent => Refusal::NoAnswer,
    }
}

/// The classes of a console's window, which Windows reports as the program's own: the console's,
/// and the one that stands for it under another terminal (`microsoft/terminal`,
/// `ConsoleControl::SetWindowOwner` and `InteractivityFactory.cpp`).
const CONSOLE_CLASSES: [&str; 2] = ["ConsoleWindowClass", "PseudoConsoleWindow"];

/// What is known of a top-level window.
pub(crate) struct WindowFacts<'a> {
    /// Whether this process made it.
    pub(crate) is_ours: bool,
    pub(crate) is_visible: bool,
    /// Whether it belongs to another window: a menu, a tooltip, a dialog.
    pub(crate) has_owner: bool,
    /// The name of its class.
    pub(crate) class: &'a [u16],
}

impl WindowFacts<'_> {
    fn is_console(&self) -> bool {
        CONSOLE_CLASSES
            .iter()
            .any(|class| self.class.iter().copied().eq(class.encode_utf16()))
    }

    /// Whether the window is the app's own, which has the button on the taskbar.
    pub(crate) fn is_app_window(&self) -> bool {
        self.is_ours && self.is_visible && !self.has_owner && !self.is_console()
    }
}

#[cfg(test)]
mod tests;
