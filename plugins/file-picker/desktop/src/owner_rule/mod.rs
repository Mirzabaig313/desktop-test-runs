//! Which window of the desktop the dialog belongs to.

/// The window classes of the console itself, and of its stand-in under another terminal such as
/// Windows Terminal. Windows names the program that the console serves as the owner of the first,
/// and the terminal can show the second (`microsoft/terminal`). Without this list a program built
/// with a console would find one of them beside its own window.
const CONSOLE_CLASSES: [&str; 2] = ["ConsoleWindowClass", "PseudoConsoleWindow"];

pub(crate) struct WindowFacts<'a> {
    pub(crate) is_ours: bool,
    pub(crate) is_visible: bool,
    /// It belongs to another window: a menu, a tooltip, a dialog.
    pub(crate) has_owner: bool,
    pub(crate) class: &'a [u16],
}

impl WindowFacts<'_> {
    fn is_console(&self) -> bool {
        CONSOLE_CLASSES
            .iter()
            .any(|class| self.class.iter().copied().eq(class.encode_utf16()))
    }

    pub(crate) fn is_app_window(&self) -> bool {
        self.is_ours && self.is_visible && !self.has_owner && !self.is_console()
    }
}

#[cfg(test)]
mod tests;
