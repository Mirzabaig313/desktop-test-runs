//! Windows' network connectivity hint and the default route's interface (`iphlpapi.dll`).
//!
//! The hint's functions need Windows 10 version 2004 (build 19041). They are looked up at run time,
//! as a program linked to a function that its Windows lacks does not start.
//!
//! The kind is the type of the interface that `GetBestInterfaceEx` picks from the route table.
//! `NotifyRouteChange2` tells of its changes. `NotifyIpInterfaceChange` does not: it reports the
//! interfaces and their settings, not the routes.
//!
//! The library is never freed, so its functions stay. A registration's context is a box that
//! Windows passes to each callback. It is freed only after `CancelMibChangeNotify2` succeeded,
//! which waits for a running callback. When the cancel fails the box is leaked, as a callback can
//! still come.

use std::ffi::{CStr, c_void};
use std::mem::offset_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::OnceLock;

use framebind_text::unwind::drop_panic_payload;
use windows::Win32::Foundation::{HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetBestInterfaceEx, GetIfEntry2, MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_NOTIFICATION_TYPE,
    NotifyRouteChange2,
};
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0,
    NL_NETWORK_CONNECTIVITY_HINT, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, w};

use crate::hint_rules::{ConnectivityHint, find_functions};
use crate::hint_source::{Hints, OnSystemChange, Registration};

#[cfg(test)]
mod tests;

/// An address of TEST-NET-1 (RFC 5737), which is on no network, so its route is the default route.
/// No packet is sent to it.
const DOCUMENTATION_IPV4: [u8; 4] = [192, 0, 2, 1];
/// 2001:db8::1, of the documentation prefix (RFC 3849), for a network with no IPv4 route.
const DOCUMENTATION_IPV6: [u8; 16] = [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];

// The hand-written struct has the layout of the one in Windows' metadata.
const _: () = {
    type Ours = ConnectivityHint;
    type Theirs = NL_NETWORK_CONNECTIVITY_HINT;
    assert!(size_of::<Ours>() == size_of::<Theirs>());
    assert!(align_of::<Ours>() == align_of::<Theirs>());
    assert!(offset_of!(Ours, level) == offset_of!(Theirs, ConnectivityLevel));
    assert!(offset_of!(Ours, cost) == offset_of!(Theirs, ConnectivityCost));
    assert!(offset_of!(Ours, approaching_data_limit) == offset_of!(Theirs, ApproachingDataLimit));
    assert!(offset_of!(Ours, over_data_limit) == offset_of!(Theirs, OverDataLimit));
    assert!(offset_of!(Ours, roaming) == offset_of!(Theirs, Roaming));
};

/// `NETIOAPI_API GetNetworkConnectivityHint(NL_NETWORK_CONNECTIVITY_HINT *ConnectivityHint)`
/// (`netioapi.h`). Returns a Win32 error code.
type GetHint = unsafe extern "system" fn(*mut ConnectivityHint) -> u32;
/// `VOID (*PNETWORK_CONNECTIVITY_HINT_CHANGE_CALLBACK)(PVOID CallerContext,
/// NL_NETWORK_CONNECTIVITY_HINT ConnectivityHint)` (`netioapi.h`).
type ChangeCallback = unsafe extern "system" fn(*const c_void, ConnectivityHint);
/// `NETIOAPI_API NotifyNetworkConnectivityHintChange(PNETWORK_CONNECTIVITY_HINT_CHANGE_CALLBACK
/// Callback, PVOID CallerContext, BOOLEAN InitialNotification, PHANDLE NotificationHandle)`
/// (`netioapi.h`).
type NotifyChange =
    unsafe extern "system" fn(ChangeCallback, *const c_void, u8, *mut HANDLE) -> u32;
/// `NETIOAPI_API CancelMibChangeNotify2(HANDLE NotificationHandle)` (`netioapi.h`).
type CancelNotify = unsafe extern "system" fn(HANDLE) -> u32;

#[derive(Clone, Copy)]
struct HintFunctions {
    get: GetHint,
    notify: NotifyChange,
    cancel: CancelNotify,
}

type FoundFunction = unsafe extern "system" fn() -> isize;

impl HintFunctions {
    fn find() -> Option<HintFunctions> {
        // SAFETY: the library is Windows' own and is looked for in its system folder only, so no
        // file beside the program takes its place. The handle is never freed, so the functions
        // stay.
        let library =
            unsafe { LoadLibraryExW(w!("iphlpapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) };
        let library = library.ok()?;
        let find = |name: &CStr| {
            // SAFETY: the library is loaded, and the name is a C string that outlives the call.
            unsafe { GetProcAddress(library, PCSTR(name.as_ptr().cast())) }
        };
        let [get, notify, cancel] = find_functions(find)?;
        // SAFETY: `find_functions` gives the functions in the order of its names, each name has the
        // signature of its type (`netioapi.h`), and all are function pointers of one size.
        Some(unsafe {
            HintFunctions {
                get: std::mem::transmute::<FoundFunction, GetHint>(get),
                notify: std::mem::transmute::<FoundFunction, NotifyChange>(notify),
                cancel: std::mem::transmute::<FoundFunction, CancelNotify>(cancel),
            }
        })
    }
}

/// Looks its functions up at the first use. Without them there is no hint and no registration.
pub(crate) struct SystemHints {
    functions: OnceLock<Option<HintFunctions>>,
}

impl SystemHints {
    pub(crate) fn new() -> SystemHints {
        SystemHints {
            functions: OnceLock::new(),
        }
    }

    fn functions(&self) -> Option<HintFunctions> {
        *self.functions.get_or_init(HintFunctions::find)
    }
}

impl Hints for SystemHints {
    fn hint(&self) -> Option<ConnectivityHint> {
        let get = self.functions()?.get;
        let mut hint = ConnectivityHint::default();
        // SAFETY: `get` is `GetNetworkConnectivityHint`, which writes one hint to the live value it
        // is given. Every bit pattern is a valid `ConnectivityHint`.
        let result = unsafe { get(&raw mut hint) };
        (result == NO_ERROR.0).then_some(hint)
    }

    fn interface_type(&self) -> Option<u32> {
        interface_type(default_interface()?)
    }

    fn register_hint(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>> {
        let functions = self.functions()?;
        // SAFETY: `notify` is `NotifyNetworkConnectivityHintChange`, and `hint_changed` has its
        // callback's signature. `start` gives a context that lives until the cancel, and a live
        // handle to write.
        let register = |context, handle| unsafe {
            (functions.notify)(hint_changed, context, INITIAL_NOTIFICATION, handle)
        };
        let registration = SystemRegistration::start(functions.cancel, on_change, register)?;
        Some(Box::new(registration))
    }

    fn register_routes(&self, on_change: OnSystemChange) -> Option<Box<dyn Registration>> {
        let cancel = self.functions()?.cancel;
        // SAFETY: `route_changed` has the callback's signature, both address families are asked
        // for, and `start` gives a context that lives until the cancel, and a live handle to write.
        let register = |context, handle| unsafe {
            NotifyRouteChange2(AF_UNSPEC, Some(route_changed), context, false, handle).0
        };
        let registration = SystemRegistration::start(cancel, on_change, register)?;
        Some(Box::new(registration))
    }
}

/// A true `BOOLEAN`: the callback also comes once at the registration.
const INITIAL_NOTIFICATION: u8 = 1;

struct SystemRegistration {
    handle: HANDLE,
    /// From `Box::into_raw`. Lent to Windows until the cancel succeeded.
    context: *mut OnSystemChange,
    cancel: CancelNotify,
}

// SAFETY: only the drop uses the handle and the context. The cancel may run on any thread but the
// callback's own, and the context is `Send` and `Sync` (`OnSystemChange`).
unsafe impl Send for SystemRegistration {}

impl Registration for SystemRegistration {}

impl SystemRegistration {
    /// Lends `on_change` to Windows with `register`, which gets the callback's context and the
    /// place for the handle, and returns a Win32 error code. `None` when Windows refuses.
    fn start(
        cancel: CancelNotify,
        on_change: OnSystemChange,
        register: impl FnOnce(*const c_void, *mut HANDLE) -> u32,
    ) -> Option<SystemRegistration> {
        let context = Box::into_raw(Box::new(on_change));
        let mut handle = HANDLE::default();
        if register(context.cast_const().cast(), &raw mut handle) != NO_ERROR.0 {
            // SAFETY: `context` is from `Box::into_raw` above, and a refused registration makes no
            // callback that could use it.
            drop(unsafe { Box::from_raw(context) });
            return None;
        }
        Some(SystemRegistration {
            handle,
            context,
            cancel,
        })
    }
}

impl Drop for SystemRegistration {
    /// Waits for a running callback, so it must not run inside one.
    fn drop(&mut self) {
        // SAFETY: the handle is the one `start` was given, and this is its one cancel. No callback
        // drops a registration: it holds the engine's end, never the source.
        let result = unsafe { (self.cancel)(self.handle) };
        if result == NO_ERROR.0 {
            // SAFETY: `context` is from `Box::into_raw` in `start` and freed here only. After the
            // cancel no callback runs or comes.
            drop(unsafe { Box::from_raw(self.context) });
        }
    }
}

/// Ignores the hint it is given: with two callbacks at once, the one that reports last can hold the
/// older hint. The source reads anew under its lock.
unsafe extern "system" fn hint_changed(context: *const c_void, _hint: ConnectivityHint) {
    // SAFETY: Windows passes the context it was lent, during its registration.
    unsafe { call_back(context) };
}

/// Ignores the entry it is given, which is incomplete.
unsafe extern "system" fn route_changed(
    context: *const c_void,
    _row: *const MIB_IPFORWARD_ROW2,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: Windows passes the context it was lent, during its registration.
    unsafe { call_back(context) };
}

/// Runs the callback lent as `context`. A panic is caught, as it must not unwind into Windows'
/// frames.
///
/// # Safety
///
/// `context` is the box that [`SystemRegistration::start`] lent, and its registration's cancel has
/// not returned.
unsafe fn call_back(context: *const c_void) {
    let ran = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: by this function's contract the box lives until the cancel returned.
        let on_change = unsafe { &*context.cast::<OnSystemChange>() };
        on_change();
    }));
    if let Err(payload) = ran {
        drop_panic_payload(payload);
    }
}

/// The index of the interface that carries the default route, of IPv4 or else of IPv6.
fn default_interface() -> Option<u32> {
    let ipv4 = SOCKADDR_IN {
        sin_family: AF_INET,
        sin_addr: IN_ADDR {
            S_un: IN_ADDR_0 {
                S_addr: u32::from_ne_bytes(DOCUMENTATION_IPV4),
            },
        },
        ..Default::default()
    };
    let ipv6 = SOCKADDR_IN6 {
        sin6_family: AF_INET6,
        sin6_addr: IN6_ADDR {
            u: IN6_ADDR_0 {
                Byte: DOCUMENTATION_IPV6,
            },
        },
        ..Default::default()
    };
    // SAFETY: each pointer is to a whole socket address of the family it names, live for the call.
    unsafe {
        best_interface(ptr::from_ref(&ipv4).cast())
            .or_else(|| best_interface(ptr::from_ref(&ipv6).cast()))
    }
}

/// The index of the interface with the best route to `address`.
///
/// # Safety
///
/// `address` points to a live socket address, whole for the family it names.
unsafe fn best_interface(address: *const SOCKADDR) -> Option<u32> {
    let mut index = 0;
    // SAFETY: `address` is valid by this function's contract, and `index` is live over the call.
    let result = unsafe { GetBestInterfaceEx(address, &raw mut index) };
    (result == NO_ERROR.0).then_some(index)
}

/// The interface's `IF_TYPE_*` number.
fn interface_type(index: u32) -> Option<u32> {
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    // SAFETY: the row is live over the call. It names its interface by the index, with a zero LUID,
    // as the function asks.
    let result = unsafe { GetIfEntry2(&raw mut row) };
    (result == NO_ERROR).then_some(row.Type)
}
