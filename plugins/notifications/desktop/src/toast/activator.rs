//! The app's class, as the two COM objects that Windows calls for a tap: the class object
//! (`IClassFactory`), which makes an object, and that one (`INotificationActivationCallback`), which
//! is called with the toast's launch text.
//!
//! The objects are written out by hand, as those of `framebind-windows` are: a block that starts with
//! the address of its method table and counts its references; the last `Release` frees it. Each holds
//! the [`TapDoor`] and nothing else.
//!
//! COM calls every method on threads of its own, several at once, and any program of the user can
//! make it do so. No panic leaves a method ([`guarded`]). [`activate`] reads the launch text up to a
//! limit, hands it to the door and is over. The app id and the input that come with a call are not
//! read.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use framebind_text::unwind::drop_panic_payload;
use windows::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, CO_E_SERVER_STOPPING, E_FAIL, E_NOINTERFACE, E_POINTER, S_OK,
};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CoRegisterClassObject, CoRevokeClassObject, IClassFactory,
    IClassFactory_Vtbl, REGCLS_MULTIPLEUSE,
};
use windows::Win32::UI::Notifications::{
    INotificationActivationCallback, INotificationActivationCallback_Vtbl,
    NOTIFICATION_USER_INPUT_DATA,
};
use windows::core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR};

use super::apartment::keep_com;
use crate::toast_rules::identity::ClassId;
use crate::toast_rules::launch::MAX_LAUNCH_UNITS;
use crate::toast_surface::NoToast;
use crate::toast_taps::{ServedClass, TapDoor};

/// Has COM bring the calls of `class` to `door`, on threads of COM's.
///
/// The thread that asks is in the process's multithreaded apartment, which stays
/// (`apartment::keep_com`), so the class outlives the thread.
pub(super) fn serve(class: ClassId, door: Arc<dyn TapDoor>) -> Result<ServedClass, NoToast> {
    keep_com()?;
    let factory = new_factory(door);
    let class = GUID::from_u128(class.number());
    // SAFETY: `class` is this frame's and `factory` a held object; COM takes a reference of its own.
    let number = unsafe {
        CoRegisterClassObject(
            &raw const class,
            &factory,
            CLSCTX_LOCAL_SERVER,
            REGCLS_MULTIPLEUSE,
        )
    }?;
    Ok(ServedClass(number))
}

/// Takes the class back. An object that another program holds stays, and its calls find a closed
/// door.
pub(super) fn revoke(served: ServedClass) {
    // SAFETY: the number is one that `serve` got, revoked once. A failure leaves the class until the
    // process ends, with a closed door.
    let _ = unsafe { CoRevokeClassObject(served.0) };
}

/// A method table of one of the two objects.
trait Methods: Sized + 'static {
    /// What the table is of.
    type Interface: Interface;
}

impl Methods for IClassFactory_Vtbl {
    type Interface = IClassFactory;
}

impl Methods for INotificationActivationCallback_Vtbl {
    type Interface = INotificationActivationCallback;
}

static FACTORY: IClassFactory_Vtbl = IClassFactory_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: query_interface::<IClassFactory_Vtbl>,
        AddRef: add_ref::<IClassFactory_Vtbl>,
        Release: release::<IClassFactory_Vtbl>,
    },
    CreateInstance: create_instance,
    LockServer: lock_server,
};

static ACTIVATOR: INotificationActivationCallback_Vtbl = INotificationActivationCallback_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: query_interface::<INotificationActivationCallback_Vtbl>,
        AddRef: add_ref::<INotificationActivationCallback_Vtbl>,
        Release: release::<INotificationActivationCallback_Vtbl>,
    },
    Activate: activate,
};

#[repr(C)]
struct Object<M: 'static> {
    /// First: the object's address is the address of this one.
    methods: &'static M,
    references: AtomicU32,
    door: Arc<dyn TapDoor>,
}

pub(super) fn new_factory(door: Arc<dyn TapDoor>) -> IClassFactory {
    new_object(&FACTORY, door)
}

fn new_object<M: Methods>(methods: &'static M, door: Arc<dyn TapDoor>) -> M::Interface {
    let object = Box::new(Object {
        methods,
        references: AtomicU32::new(1),
        door,
    });
    // SAFETY: the block starts with the address of the method table of `M::Interface` (`Methods`),
    // and the one reference it counts goes to the value made here, whose drop calls `release`.
    unsafe { M::Interface::from_raw(Box::into_raw(object).cast()) }
}

/// Runs a method's body. After a panic, whose payload is dropped here, the call has failed.
fn guarded(body: impl FnOnce() -> HRESULT) -> HRESULT {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        E_FAIL
    })
}

/// The object a method was called on.
///
/// # Safety
///
/// `this` is an address [`new_object`] made for the table `M`, of an object that is held through
/// `'a`: what COM asks of whoever calls a method.
unsafe fn object<'a, M: Methods>(this: *mut c_void) -> &'a Object<M> {
    // SAFETY: the caller's duty. Only the count changes in it, which is atomic, and the door may be
    // used from any thread.
    unsafe { &*this.cast::<Object<M>>() }
}

/// # Safety
///
/// COM's: `this` is a held object of the table `M`, `iid` is null or may be read, and `found` is null
/// or may be written.
unsafe extern "system" fn query_interface<M: Methods>(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    guarded(|| {
        if iid.is_null() || found.is_null() {
            return E_POINTER;
        }
        // SAFETY: neither is null, so the one may be read and the other written (the caller's duty).
        // The interface given out is this object's only one, with a reference of its own.
        unsafe {
            if ![M::Interface::IID, IUnknown::IID].contains(&*iid) {
                found.write(ptr::null_mut());
                return E_NOINTERFACE;
            }
            add_ref::<M>(this);
            found.write(this);
        }
        S_OK
    })
}

/// # Safety
///
/// COM's: `this` is a held object of the table `M`.
unsafe extern "system" fn add_ref<M: Methods>(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty. Nothing here panics, so there is no guard.
    let references = unsafe { &object::<M>(this).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
///
/// COM's: `this` is a held object of the table `M`, and the caller gives up one reference.
unsafe extern "system" fn release<M: Methods>(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty.
    let left = unsafe { &object::<M>(this).references }
        .fetch_sub(1, Ordering::Release)
        .wrapping_sub(1);
    if left == 0 {
        // Every other holder's use of the object is over before it is freed.
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, so nobody uses the block again, which `new_object`
        // made with `Box::into_raw`.
        let object = unsafe { Box::from_raw(this.cast::<Object<M>>()) };
        // The door's drop can be the last one, with the half's own values in it.
        let _ = guarded(|| {
            drop(object);
            S_OK
        });
    }
    left
}

/// Makes the object that is called for a tap, unless the half closed.
///
/// # Safety
///
/// COM's: `this` is a held class object, `iid` is null or may be read, and `found` is null or may be
/// written.
unsafe extern "system" fn create_instance(
    this: *mut c_void,
    outer: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    guarded(|| {
        if found.is_null() {
            return E_POINTER;
        }
        // SAFETY: it is not null, so it may be written (the caller's duty).
        unsafe { found.write(ptr::null_mut()) };
        if !outer.is_null() {
            return CLASS_E_NOAGGREGATION;
        }
        // SAFETY: the caller's duty.
        let door = unsafe { &object::<IClassFactory_Vtbl>(this).door };
        if !door.is_open() {
            return CO_E_SERVER_STOPPING;
        }
        let activator = new_object(&ACTIVATOR, Arc::clone(door));
        // SAFETY: `activator` is held through the call, and the two pointers are the caller's.
        unsafe { activator.query(iid, found) }
    })
}

/// A program that holds the class does not keep the app alive: its user closes it.
///
/// # Safety
///
/// COM's: none of the arguments is used.
unsafe extern "system" fn lock_server(_this: *mut c_void, _lock: BOOL) -> HRESULT {
    S_OK
}

/// The tap. A launch text that is none, or that nobody here wrote, has succeeded too: the window
/// comes, and there is nothing to try again.
///
/// # Safety
///
/// COM's: `this` is a held activator, and `launch` is null or a text that ends in a NUL and lives
/// through the call.
unsafe extern "system" fn activate(
    this: *mut c_void,
    _app_id: PCWSTR,
    launch: PCWSTR,
    _input: *const NOTIFICATION_USER_INPUT_DATA,
    _count: u32,
) -> HRESULT {
    guarded(|| {
        // SAFETY: the caller's duty.
        let object = unsafe { object::<INotificationActivationCallback_Vtbl>(this) };
        // SAFETY: the caller's duty.
        let launch = unsafe { launch_units(launch) };
        if Arc::clone(&object.door).knock(&launch) {
            S_OK
        } else {
            CO_E_SERVER_STOPPING
        }
    })
}

/// The units of `text` without its NUL. Of one that is too long for a launch text, one unit more than
/// that has, by which it is refused; the rest is not read.
///
/// # Safety
///
/// `text` is null, or ends in a NUL and lives through the call.
unsafe fn launch_units(text: PCWSTR) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    // SAFETY: each unit is read only when no NUL came before it (the caller's duty).
    let units = (0..=MAX_LAUNCH_UNITS).map(|at| unsafe { text.0.add(at).read() });
    units.take_while(|unit| *unit != 0).collect()
}
