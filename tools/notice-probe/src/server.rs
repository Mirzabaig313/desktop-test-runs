//! Q5: the program as the COM server of its notifications, and the call that has to start it.

use std::ffi::c_void;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::CLASS_E_NOAGGREGATION;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoRegisterClassObject, CoRevokeClassObject, IClassFactory, IClassFactory_Impl,
    REGCLS_MULTIPLEUSE,
};
use windows::Win32::System::Environment::GetCommandLineW;
use windows::Win32::UI::Notifications::{
    INotificationActivationCallback, INotificationActivationCallback_Impl,
    NOTIFICATION_USER_INPUT_DATA,
};
use windows_core::{BOOL, GUID, HSTRING, IUnknown, Interface, PCWSTR, Ref, Result, h, implement};

use crate::{folder, log, told};

/// Made for this probe, used by nothing else.
pub const CLASS: GUID = GUID::from_u128(0x6b1f0a52_93c4_4e0e_9d1b_57e2a4c8f310);

/// The class id as the registry writes it.
pub const CLASS_TEXT: &str = "{6B1F0A52-93C4-4E0E-9D1B-57E2A4C8F310}";

/// How long a started server waits for its call.
const CALL_LIMIT: Duration = Duration::from_secs(20);

#[implement(INotificationActivationCallback)]
struct Activator(Mutex<Sender<()>>);

impl INotificationActivationCallback_Impl for Activator_Impl {
    fn Activate(
        &self,
        id: &PCWSTR,
        arguments: &PCWSTR,
        _data: *const NOTIFICATION_USER_INPUT_DATA,
        count: u32,
    ) -> Result<()> {
        let text = |text: &PCWSTR| {
            if text.is_null() {
                "null".to_owned()
            } else {
                String::from_utf16_lossy(unsafe { text.as_wide() })
            }
        };
        log(&format!(
            "Q5 the started program got Activate: id {}, arguments {}, {count} inputs",
            text(id),
            text(arguments)
        ));
        if let Ok(sender) = self.0.lock() {
            let _ = sender.send(());
        }
        Ok(())
    }
}

#[implement(IClassFactory)]
struct Factory(Sender<()>);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        interface: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let activator: INotificationActivationCallback =
            Activator(Mutex::new(self.0.clone())).into();
        unsafe { activator.query(interface, object).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

/// The program as COM started it.
pub fn run() -> ExitCode {
    let line = unsafe { GetCommandLineW() };
    let line = String::from_utf16_lossy(unsafe { line.as_wide() });
    // The folder's path holds the user's name.
    let line = line.replace(&*folder().to_string_lossy(), "<folder>");
    log(&format!("Q5 the started program's command line: {line}"));
    let result = serve();
    told("Q5 the started program's class object", &result);
    ExitCode::SUCCESS
}

fn serve() -> Result<()> {
    let (sender, calls) = channel();
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let factory: IClassFactory = Factory(sender).into();
        let cookie =
            CoRegisterClassObject(&CLASS, &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE)?;
        if calls.recv_timeout(CALL_LIMIT).is_err() {
            log("Q5 the started program got no Activate");
        }
        // The answer goes out before the class does.
        thread::sleep(Duration::from_millis(500));
        CoRevokeClassObject(cookie)
    }
}

/// Makes an object of the class, as Windows does for a click, and calls it.
pub fn call(id: &str, prefix: &str) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let object: Result<IUnknown> = CoCreateInstance(&CLASS, None, CLSCTX_LOCAL_SERVER);
        told(&format!("{prefix} CoCreateInstance"), &object);
        let callback = object?.cast::<INotificationActivationCallback>();
        told(&format!("{prefix} QueryInterface"), &callback);
        let called = callback?.Activate(&HSTRING::from(id), h!("1;3;7"), &[]);
        told(&format!("{prefix} Activate"), &called);
    }
    // The started program ends, so the next call starts one again.
    thread::sleep(Duration::from_secs(3));
    Ok(())
}
