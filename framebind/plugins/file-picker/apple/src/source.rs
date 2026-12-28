//! The plugin's [`PickerSource`] over a [`Screen`]. A pick asks the main thread for the picker and
//! waits on its own thread. A cancel closes the picker and ends the wait.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::platform::{
    ItemReader, PickCancel, PickReply, PickedItem, PickerSource, Shown,
};

use crate::outcome::{Outcome, PickAnswer, new_pick};

/// Unique in the whole process, as two halves share one main thread.
static NEXT_PICK: AtomicU64 = AtomicU64::new(1);

/// The platform's picker, which lives on the main thread. Both methods only queue work for that
/// thread and return. `present` runs on a pick's thread, `dismiss` on the shared control thread.
pub(crate) trait Screen: Send + Sync {
    /// Shows a picker offering `types`, none for any file, unless `answer` is not wanted by then.
    /// The picker's end goes to `answer`.
    fn present(&self, pick: u64, types: &[&str], answer: PickAnswer);

    fn dismiss(&self, pick: u64);
}

/// The file the user picked, on its way from the main thread to the pick's.
pub(crate) trait PickedFile: Send {
    /// Reads the file on the pick's thread. A wait that `reader` does not see needs its own hook on
    /// `cancel`.
    fn read(
        self: Box<Self>,
        reader: &ItemReader<'_>,
        cancel: &PickCancel,
    ) -> Result<PickReply, PluginError>;
}

pub(crate) struct ScreenSource {
    screen: Arc<dyn Screen>,
}

impl ScreenSource {
    pub(crate) fn new(screen: Arc<dyn Screen>) -> ScreenSource {
        ScreenSource { screen }
    }
}

impl PickerSource for ScreenSource {
    fn show(&self, types: &[&str], cancel: &PickCancel) -> Result<Shown, PluginError> {
        let pick = NEXT_PICK.fetch_add(1, Ordering::Relaxed);
        let (wait, answer, refusal) = new_pick();
        self.screen.present(pick, types, answer);
        // After `present`, so that the main thread finds the picker before it is asked to close it.
        let screen = Arc::clone(&self.screen);
        cancel.on_cancel(move || {
            // Refused first, so that a picker still waiting for its turn is not shown after the
            // close. The wait ends last, so that the next pick's picker is queued behind the close.
            refusal.refuse();
            screen.dismiss(pick);
            refusal.end();
        });
        match wait.wait() {
            Outcome::Picked(file) => Ok(Shown::Picked(Box::new(ScreenItem {
                file,
                cancel: cancel.clone(),
            }))),
            Outcome::Closed => Ok(Shown::Closed),
            Outcome::Failed(code) => Err(code.into()),
        }
    }
}

struct ScreenItem {
    file: Box<dyn PickedFile>,
    cancel: PickCancel,
}

impl PickedItem for ScreenItem {
    fn read(self: Box<Self>, reader: &ItemReader<'_>) -> Result<PickReply, PluginError> {
        let ScreenItem { file, cancel } = *self;
        file.read(reader, &cancel)
    }
}
