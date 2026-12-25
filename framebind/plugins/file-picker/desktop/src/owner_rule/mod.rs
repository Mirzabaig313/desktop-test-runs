//! Which window of the desktop the dialog belongs to.

/// The classes of a console's window: the console's own, and the one that stands for it under
/// another terminal, such as Windows Terminal. Windows gives the program that the console serves as
/// the process of the first (`ConsoleControl::SetWindowOwner` in `microsoft/terminal`), and the
/// terminal can show the second (`InteractivityFactory.cpp` there). So a program built with a
/// console would find one beside its own window.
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

    /// Whether the window is the app's own, which the dialog is shown over.
    pub(crate) fn is_app_window(&self) -> bool {
        self.is_ours && self.is_visible && !self.has_owner && !self.is_console()
    }
}

#[cfg(test)]
mod tests;
