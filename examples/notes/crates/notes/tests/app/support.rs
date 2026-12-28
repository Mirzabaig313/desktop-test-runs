//! The app in a test: its files in a folder of the test's own, and a secure store in memory.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use framebind_core::plugin::{NativeSide, Outgoing, PluginBridge};
use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{
    ErrorCode, FoundSecret, Hardware, Kept, KeptIn, KeyHolder, Readers, SecretKeeper,
    SecureStoreEngine, Strength, UnlockCancel,
};
use framebind_test::accesskit::Role;
use framebind_test::plugin::half::HalfDriver;
use framebind_test::{Finder, TestApp, TestAppConfig};

/// Only ends a test that hangs.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// How often a thread that waits looks again.
const POLL: Duration = Duration::from_millis(1);

/// The secure stores of a process take turns, and one that finds another at work can answer `Busy`.
/// So the tests take turns too.
static TURN: Mutex<()> = Mutex::new(());

/// What the system's store holds. A clone is the same store.
#[derive(Clone)]
pub struct FakeStore {
    readers: Readers,
    state: Arc<Mutex<State>>,
    /// Held by a test that wants a put or a get to wait.
    gate: Arc<Mutex<()>>,
}

#[derive(Default)]
struct State {
    secrets: HashMap<String, Vec<u8>>,
    /// What every call answers, when there is one.
    refusal: Option<ErrorCode>,
    /// What a put answers after it has stored.
    late_error: Option<ErrorCode>,
    /// The folder of notes to read at each put.
    watched: Option<PathBuf>,
    files_at_put: String,
    /// Whether the system's window to unlock the store is open.
    has_window: bool,
}

impl FakeStore {
    pub fn new(readers: Readers) -> FakeStore {
        FakeStore {
            readers,
            state: Arc::default(),
            gate: Arc::default(),
        }
    }

    pub fn refuse(&self, refusal: Option<ErrorCode>) {
        self.lock().refusal = refusal;
    }

    pub fn fail_after_the_next_puts(&self, error: Option<ErrorCode>) {
        self.lock().late_error = error;
    }

    pub fn watch(&self, folder: &Folder) {
        self.lock().watched = Some(folder.notes());
    }

    /// What the notes' files held when the last password was stored.
    pub fn files_at_put(&self) -> String {
        self.lock().files_at_put.clone()
    }

    /// `unlock` then waits for the user in a window, until it is cancelled.
    pub fn ask_the_user(&self) {
        self.lock().has_window = true;
    }

    fn has_window(&self) -> bool {
        self.lock().has_window
    }

    pub fn wait_for_no_window(&self) {
        let start = Instant::now();
        while self.has_window() {
            assert!(start.elapsed() < HANG_GUARD, "the window stays open");
            std::thread::sleep(POLL);
        }
    }

    /// Lets every put and get wait until the guard drops.
    pub fn hold(&self) -> MutexGuard<'_, ()> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn put_from_outside(&self, name: &str, secret: &[u8]) {
        self.lock().secrets.insert(name.to_owned(), secret.to_vec());
    }

    /// Puts something else in the place of every secret.
    pub fn replace_all(&self, with: &[u8]) {
        for secret in self.lock().secrets.values_mut() {
            *secret = with.to_vec();
        }
    }

    pub fn lose_everything(&self) {
        self.lock().secrets.clear();
    }

    pub fn secrets(&self) -> Vec<Vec<u8>> {
        self.lock().secrets.values().cloned().collect()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self) -> Result<MutexGuard<'_, State>, ErrorCode> {
        let state = self.lock();
        match state.refusal {
            Some(refusal) => Err(refusal),
            None => Ok(state),
        }
    }
}

impl SecretKeeper for FakeStore {
    fn readers(&self) -> Readers {
        self.readers
    }

    fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
        Ok(Hardware::CertainlyNone)
    }

    fn security(&self, _: Strength) -> Result<KeyHolder, ErrorCode> {
        self.open().map(|_| KeyHolder::Software)
    }

    fn look(&self, name: &str) -> Result<Kept, ErrorCode> {
        let is_there = self.open()?.secrets.contains_key(name);
        Ok(if is_there {
            Kept::Secret
        } else {
            Kept::Nothing
        })
    }

    fn count(&self) -> Result<usize, ErrorCode> {
        Ok(self.open()?.secrets.len())
    }

    fn put(&self, name: &str, secret: &Secret, _: Strength) -> Result<(), ErrorCode> {
        let _waits = self.hold();
        let bytes = secret.expose().to_vec();
        let mut state = self.open()?;
        state.files_at_put = state.watched.as_deref().map_or_else(String::new, all_texts);
        state.secrets.insert(name.to_owned(), bytes);
        state.late_error.map_or(Ok(()), Err)
    }

    fn get(&self, name: &str, _: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
        let _waits = self.hold();
        let bytes = self.open()?.secrets.get(name).cloned();
        Ok(bytes.map(|bytes| FoundSecret::new(Secret::new(bytes.into()), KeptIn::Software)))
    }

    fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        Ok(self.open()?.secrets.remove(name).is_some())
    }

    fn clear(&self) -> Result<(), ErrorCode> {
        self.open()?.secrets.clear();
        Ok(())
    }

    fn unlock(&self, _: Strength, cancel: &UnlockCancel) -> Result<(), ErrorCode> {
        if self.has_window() {
            while !cancel.is_cancelled() {
                std::thread::sleep(POLL);
            }
            self.lock().has_window = false;
            return Err(ErrorCode::Cancelled);
        }
        self.lock().refusal = None;
        Ok(())
    }
}

/// Runs the app's calls on the store as a host does: beside the app, with their cancels.
struct Host {
    half: Arc<HalfDriver>,
    app: PluginBridge,
    cancelled: Arc<Mutex<Vec<u64>>>,
}

impl NativeSide for Host {
    fn send(&self, message: Outgoing) {
        match &message {
            Outgoing::Call {
                id,
                method,
                payload,
                ..
            } => {
                let (id, method, payload) = (*id, *method, payload.clone());
                let (half, app) = (Arc::clone(&self.half), self.app.clone());
                let cancelled = Arc::clone(&self.cancelled);
                std::thread::spawn(move || {
                    let call = half.call(method, payload);
                    loop {
                        if let Some(answer) = call.try_answer() {
                            app.reply(id, answer);
                            return;
                        }
                        if ids(&cancelled).contains(&id) {
                            half.cancel(&call);
                            return;
                        }
                        std::thread::sleep(POLL);
                    }
                });
            }
            Outgoing::Cancel { id, .. } => ids(&self.cancelled).push(*id),
            _ => {}
        }
    }
}

fn ids(cancelled: &Mutex<Vec<u64>>) -> MutexGuard<'_, Vec<u64>> {
    cancelled.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The texts of all files in `folder`.
fn all_texts(folder: &Path) -> String {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .collect()
}

/// A folder that goes when the test ends.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(test: &str) -> Folder {
        let name = format!("framebind-notes-app-{}-{test}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("the test's folder is made");
        Folder(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn notes(&self) -> PathBuf {
        self.0.join("notes")
    }

    /// The files of the notes whose text holds `part`.
    pub fn files_with(&self, part: &str) -> Vec<PathBuf> {
        let entries = fs::read_dir(self.notes()).into_iter().flatten().flatten();
        let paths = entries.map(|entry| entry.path());
        // A file that the app still writes is about to get another name.
        paths
            .filter(|path| path.extension().is_none_or(|end| end != "tmp"))
            .filter(|path| fs::read_to_string(path).is_ok_and(|text| text.contains(part)))
            .collect()
    }

    /// What all the notes' files hold, one behind the other.
    pub fn texts(&self) -> String {
        all_texts(&self.notes())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct Screen {
    pub app: TestApp,
    woken: Receiver<()>,
    /// Last, so the turn ends after the app. `None` for a second copy beside the first.
    _turn: Option<MutexGuard<'static, ()>>,
}

impl Screen {
    pub fn open(folder: Option<&Folder>, store: &FakeStore) -> Screen {
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        Screen::start(folder, store, Some(turn))
    }

    /// A second copy of the app over the same folder.
    pub fn open_beside(_first: &Screen, folder: &Folder, store: &FakeStore) -> Screen {
        Screen::start(Some(folder), store, None)
    }

    fn start(
        folder: Option<&Folder>,
        store: &FakeStore,
        turn: Option<MutexGuard<'static, ()>>,
    ) -> Screen {
        let folder = folder.map(|folder| folder.path().to_owned());
        let config = TestAppConfig {
            // Tall enough for the whole editor.
            height_px: 4_000,
            ..TestAppConfig::default()
        };
        let mut app = TestApp::from_config(config, move || notes::app_in(folder));
        let half = HalfDriver::new(Arc::new(SecureStoreEngine::new(store.clone())));
        let bridge = app.app().plugin_bridge();
        bridge.set_native(Arc::new(Host {
            half: Arc::new(half),
            app: bridge.clone(),
            cancelled: Arc::default(),
        }));
        let (wake, woken) = channel();
        let wake = Mutex::new(wake);
        app.app_mut().set_wake(Arc::new(move || {
            let wake = wake.lock().unwrap_or_else(PoisonError::into_inner);
            // The test can have ended.
            let _ = wake.send(());
        }));
        let mut screen = Screen {
            app,
            woken,
            _turn: turn,
        };
        screen.wait_until("the notes are read", |app| {
            shows(app, "No notes yet")
                || shows(app, "Notes is already open")
                || !app.nodes(&Finder::role(Role::ListItem)).is_empty()
        });
        screen
    }

    /// Draws frames until `is_so`, and waits for the worker threads in between.
    pub fn wait_until(&mut self, what: &str, is_so: impl Fn(&mut TestApp) -> bool) {
        loop {
            self.app.settle();
            if is_so(&mut self.app) {
                return;
            }
            let woken = self.woken.recv_timeout(HANG_GUARD);
            let on_screen: Vec<&str> = texts(&mut self.app).collect();
            assert!(woken.is_ok(), "{what}: {on_screen:?}");
        }
    }

    pub fn wait_for(&mut self, label: &str) {
        self.wait_until(label, |app| shows(app, label));
    }

    pub fn press(&mut self, button: &str) {
        self.app
            .accessibility_click(&Finder::label(button).and_role(Role::Button));
        self.app.settle();
    }

    pub fn open_note(&mut self, label: &str) {
        self.app
            .accessibility_click(&Finder::label(label).and_role(Role::ListItem));
        self.app.settle();
    }

    pub fn type_into(&mut self, field: &str, text: &str) {
        let field = self.app.nodes(&Finder::label(field)).into_iter();
        let field = field
            .filter(|node| !matches!(node.role, Role::Label | Role::Heading))
            .collect::<Vec<_>>();
        let [field] = &field[..] else {
            panic!("{} such fields", field.len());
        };
        let (x, y) = field.middle_dp();
        self.app.tap_at(x, y);
        self.app.settle();
        for letter in text.chars() {
            let key = KeyEvent::new(Key::Char(letter), Modifiers::default());
            assert!(
                self.app.app_mut().key_event(key),
                "the field takes a letter"
            );
        }
        self.app.settle();
    }

    /// Lets the pause pass after which the editor saves, and waits for a file that holds `part`.
    pub fn wait_for_file(&mut self, folder: &Folder, part: &str) {
        self.app.advance_ms(1_000);
        self.wait_until(&format!("a file holds {part}"), |_| {
            !folder.files_with(part).is_empty()
        });
    }

    pub fn shows(&mut self, label: &str) -> bool {
        shows(&mut self.app, label)
    }

    /// Whether a screen reader gets `part` anywhere on the screen, alone or in a longer text.
    pub fn tells(&mut self, part: &str) -> bool {
        texts(&mut self.app).any(|text| text.contains(part))
    }
}

fn shows(app: &mut TestApp, words: &str) -> bool {
    texts(app).any(|text| text == words)
}

/// A text on the screen is the value of its node, and a control's name is its label.
fn texts(app: &mut TestApp) -> impl Iterator<Item = &str> {
    let nodes = app.tree().nodes.iter();
    nodes.flat_map(|(_, node)| [node.label(), node.value()].into_iter().flatten())
}
