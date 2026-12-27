//! What the probe puts on the machine, and its removal: a folder, registry keys, two shortcuts.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use windows::UI::Notifications::ToastNotificationManager;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_ToastActivatorCLSID,
};
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromCLSID, PROPVARIANT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE,
    REG_SZ, RRF_RT_REG_DWORD, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW,
    RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows_core::{HSTRING, Interface, PCWSTR, w};

use crate::server::{CLASS, CLASS_TEXT};
use crate::{BOTH, IDS, KEYS, LINK, folder};

/// The icon's side in pixels.
const ICON: u32 = 32;

/// Copies the program into its folder, with an icon, and registers the ids that are registered.
pub fn install() -> io::Result<()> {
    fs::create_dir_all(folder())?;
    let program = folder().join("notice-probe.exe");
    fs::copy(env::current_exe()?, &program)?;
    add_icon(&program)?;
    for id in [KEYS, BOTH] {
        // No `IconUri`: question 7 is about that.
        let key = app_key(id);
        write(HKEY_CURRENT_USER, &key, Some("DisplayName"), "Notice probe")?;
        write(HKEY_CURRENT_USER, &key, Some("CustomActivator"), CLASS_TEXT)?;
    }
    write_class(HKEY_CURRENT_USER)?;
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    for id in [LINK, BOTH] {
        write_shortcut(id, &program)?;
    }
    // The shell reads a new shortcut some time after it was written.
    thread::sleep(Duration::from_secs(5));
    Ok(())
}

fn app_key(id: &str) -> String {
    format!(r"Software\Classes\AppUserModelId\{id}")
}

fn class_key() -> String {
    format!(r"Software\Classes\CLSID\{CLASS_TEXT}")
}

/// Where Windows keeps the user's choices for one sender, once that has sent something.
fn choices_key(id: &str) -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{id}")
}

fn shortcut(id: &str) -> PathBuf {
    let roaming = env::var_os("APPDATA").expect("APPDATA is set");
    let programs = r"Microsoft\Windows\Start Menu\Programs";
    Path::new(&roaming).join(programs).join(format!("{id}.lnk"))
}

fn write_class(root: HKEY) -> io::Result<()> {
    let program = folder().join("notice-probe.exe");
    let line = format!("\"{}\"", program.display());
    write(
        root,
        &format!(r"{}\LocalServer32", class_key()),
        None,
        &line,
    )
}

/// The class for the whole machine, which COM reads where it does not read the user's.
pub fn write_machine_class() -> io::Result<()> {
    write_class(HKEY_LOCAL_MACHINE)
}

fn checked(result: WIN32_ERROR) -> io::Result<()> {
    result.ok().map_err(io::Error::from)
}

fn write(root: HKEY, key: &str, name: Option<&str>, value: &str) -> io::Result<()> {
    let bytes: Vec<u8> = value
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let name = name.map(HSTRING::from);
    let name = name
        .as_ref()
        .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    let mut open = HKEY::default();
    unsafe {
        checked(RegCreateKeyExW(
            root,
            &HSTRING::from(key),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut open,
            None,
        ))?;
        let written = checked(RegSetValueExW(open, name, None, REG_SZ, Some(&bytes)));
        let _ = RegCloseKey(open);
        written
    }
}

fn exists(root: HKEY, key: &str) -> bool {
    let mut open = HKEY::default();
    unsafe {
        let found = RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut open);
        if found == ERROR_SUCCESS {
            let _ = RegCloseKey(open);
        }
        found != ERROR_FILE_NOT_FOUND
    }
}

/// Whether user account control is on (1) or off (0).
pub fn uac() -> Option<u32> {
    let (mut value, mut size) = (0_u32, 4_u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System"),
            w!("EnableLUA"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (read == ERROR_SUCCESS).then_some(value)
}

fn write_shortcut(id: &str, program: &Path) -> windows_core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program))?;
        let store: IPropertyStore = link.cast()?;
        store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(id))?;
        let class = InitPropVariantFromCLSID(&CLASS)?;
        store.SetValue(&PKEY_AppUserModel_ToastActivatorCLSID, &class)?;
        store.Commit()?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(shortcut(id).as_path()), true)
    }
}

/// Gives the program a plain magenta icon, a colour that is easy to find on a screen.
fn add_icon(program: &Path) -> windows_core::Result<()> {
    let mut picture: Vec<u8> = Vec::new();
    // A BITMAPINFOHEADER; an icon's height counts its mask too.
    for value in [40, ICON, ICON * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        picture.extend(value.to_le_bytes());
    }
    for _ in 0..ICON * ICON {
        picture.extend([0xFF, 0x00, 0xFF, 0xFF]);
    }
    picture.resize(picture.len() + (ICON * ICON / 8) as usize, 0);
    // The list of the program's icons, with this one, number 1.
    let side = ICON as u8;
    let mut list: Vec<u8> = vec![0, 0, 1, 0, 1, 0, side, side, 0, 0, 1, 0, 32, 0];
    list.extend((picture.len() as u32).to_le_bytes());
    list.extend([1, 0]);
    let number = |n: usize| PCWSTR(std::ptr::without_provenance(n));
    let (icon, group) = (number(3), number(14));
    unsafe {
        let update = BeginUpdateResourceW(&HSTRING::from(program), false)?;
        for (kind, bytes) in [(icon, &picture), (group, &list)] {
            let data = Some(bytes.as_ptr().cast());
            UpdateResourceW(update, kind, number(1), 0, data, bytes.len() as u32)?;
        }
        EndUpdateResourceW(update, false)
    }
}

/// Takes everything away, one line for each thing that was there. A failure stops nothing: what
/// is left is what [`left`] finds.
pub fn remove_all() -> Vec<String> {
    let mut lines = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    // While the ids are still registered.
    for id in IDS {
        for (what, result) in [
            ("schedule", clear_schedule(id)),
            ("history", clear_history(id)),
        ] {
            let said = result.map_or_else(|e| format!("0x{:08X}", e.code().0), |n| n.to_string());
            lines.push(format!("{id}: {what}, toasts removed: {said}"));
        }
    }
    // Windows writes a sender's key a moment after its toast.
    thread::sleep(Duration::from_secs(2));
    for (root, name, key) in keys() {
        if exists(root, &key) {
            let result = unsafe { RegDeleteTreeW(root, &HSTRING::from(key.as_str())) };
            lines.push(format!("{name}\\{key}: {}", result.0));
        }
    }
    for path in [LINK, BOTH].map(shortcut) {
        if path.exists() {
            let removed = fs::remove_file(&path).is_ok();
            lines.push(format!("shortcut: removed {removed}"));
        }
    }
    // A program COM started may still wait for its call, for 20 s at most.
    let start = Instant::now();
    while folder().exists() {
        if fs::remove_dir_all(folder()).is_ok() {
            lines.push("folder: removed".to_owned());
        } else if start.elapsed() > Duration::from_secs(30) {
            break;
        } else {
            thread::sleep(Duration::from_millis(500));
        }
    }
    lines
}

fn clear_schedule(id: &str) -> windows_core::Result<u32> {
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))?;
    let list = notifier.GetScheduledToastNotifications()?;
    let count = list.Size()?;
    for index in (0..count).rev() {
        notifier.RemoveFromSchedule(&list.GetAt(index)?)?;
    }
    Ok(count)
}

fn clear_history(id: &str) -> windows_core::Result<u32> {
    let (all, id) = (ToastNotificationManager::History()?, HSTRING::from(id));
    let count = all.GetHistoryWithId(&id)?.Size()?;
    all.ClearWithId(&id)?;
    Ok(count)
}

fn keys() -> Vec<(HKEY, &'static str, String)> {
    let user = |key| (HKEY_CURRENT_USER, "HKCU", key);
    let mut keys = vec![user(class_key()), (HKEY_LOCAL_MACHINE, "HKLM", class_key())];
    for id in IDS {
        keys.push(user(app_key(id)));
        keys.push(user(choices_key(id)));
    }
    keys
}

/// What is still there of all this.
pub fn left() -> Vec<String> {
    let keys = keys()
        .into_iter()
        .filter(|(root, _, key)| exists(*root, key));
    let mut left: Vec<String> = keys
        .map(|(_, name, key)| format!("{name}\\{key}"))
        .collect();
    let links = [LINK, BOTH].map(|id| (shortcut(id), format!("shortcut {id}")));
    let paths = links.into_iter().chain([(folder(), "folder".to_owned())]);
    left.extend(
        paths
            .filter(|(path, _)| path.exists())
            .map(|(_, name)| name),
    );
    left
}
