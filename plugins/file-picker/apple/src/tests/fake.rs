//! A picker the test drives, in place of the main thread and the system's.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use framebind_core::plugin::PluginError;
use framebind_plugin_file_picker::platform::{ItemReader, PickCancel, PickReply};

use super::{LONG, lock};
use crate::half::FilePickerHalf;
use crate::outcome::PickAnswer;
use crate::source::{PickedFile, Screen};

/// What the half asked of the picker.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// A picker for these types.
    Present(Vec<String>),
    /// The close of the picker presented as this one, counted from 0, and whether its pick was
    /// still wanted then.
    Dismiss(usize, bool),
}

/// Tells on the first that `present` runs, then waits for the second.
type Gate = (Sender<()>, Receiver<()>);

/// Keeps each pick's answer until the test ends it.
pub(crate) struct FakeScreen {
    shown: Mutex<Vec<(u64, Arc<PickAnswer>)>>,
    asked: Sender<Asked>,
    /// For the next `present`.
    gate: Mutex<Option<Gate>>,
}

impl FakeScreen {
    /// A picker, and what it is asked, in order.
    pub(crate) fn new() -> (Arc<FakeScreen>, Receiver<Asked>) {
        let (asked, log) = mpsc::channel();
        let screen = FakeScreen {
            shown: Mutex::default(),
            asked,
            gate: Mutex::default(),
        };
        (Arc::new(screen), log)
    }

    pub(crate) fn half(self: &Arc<FakeScreen>) -> Arc<FilePickerHalf> {
        let screen: Arc<dyn Screen> = Arc::<FakeScreen>::clone(self);
        Arc::new(FilePickerHalf::with_screen(Some(screen)))
    }

    /// The answer of picker number `index`.
    pub(crate) fn answer(&self, index: usize) -> Arc<PickAnswer> {
        Arc::clone(&lock(&self.shown)[index].1)
    }

    /// The system lets go of every picker, with what would tell its end.
    pub(crate) fn drop_answers(&self) {
        let dropped = std::mem::take(&mut *lock(&self.shown));
        drop(dropped);
    }

    /// The next `present` tells on the receiver that it runs, then waits for the sender.
    pub(crate) fn hold_present(&self) -> (Receiver<()>, Sender<()>) {
        let (runs_to, runs) = mpsc::channel();
        let (go, go_from) = mpsc::channel();
        *lock(&self.gate) = Some((runs_to, go_from));
        (runs, go)
    }
}

impl Screen for FakeScreen {
    fn present(&self, pick: u64, types: &[&str], answer: PickAnswer) {
        let gate = lock(&self.gate).take();
        if let Some((runs_to, go_from)) = gate {
            let _ = runs_to.send(());
            let _ = go_from.recv_timeout(LONG);
        }
        lock(&self.shown).push((pick, Arc::new(answer)));
        let types = types.iter().map(|text| (*text).to_owned()).collect();
        let _ = self.asked.send(Asked::Present(types));
    }

    fn dismiss(&self, pick: u64) {
        let asked = lock(&self.shown)
            .iter()
            .enumerate()
            .find(|(_, (shown, _))| *shown == pick)
            .map(|(index, (_, answer))| Asked::Dismiss(index, answer.is_wanted()));
        let asked = asked.expect("a picker is shown before it is closed");
        let _ = self.asked.send(asked);
    }
}

/// Tells when the file that holds it is let go.
pub(crate) struct DropTell(pub(crate) Sender<()>);

impl Drop for DropTell {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// A picked file with these values.
pub(crate) struct FakeFile {
    pub(crate) name: String,
    pub(crate) mime_type: Option<String>,
    pub(crate) bytes: Vec<u8>,
    #[expect(dead_code, reason = "held for its drop")]
    pub(crate) dropped: Option<DropTell>,
}

impl FakeFile {
    pub(crate) fn named(name: &str) -> FakeFile {
        FakeFile {
            name: name.to_owned(),
            mime_type: Some("text/plain".to_owned()),
            bytes: b"abc".to_vec(),
            dropped: None,
        }
    }
}

impl PickedFile for FakeFile {
    fn read(
        self: Box<Self>,
        reader: &ItemReader<'_>,
        _: &PickCancel,
    ) -> Result<PickReply, PluginError> {
        let mut bytes = self.bytes.as_slice();
        reader.read(&self.name, self.mime_type.as_deref(), None, &mut bytes)
    }
}
