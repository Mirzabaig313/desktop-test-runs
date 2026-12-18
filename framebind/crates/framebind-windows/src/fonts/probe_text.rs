//! The text of one question to DirectWrite, as the COM object it reads the text from
//! (`IDWriteTextAnalysisSource`).
//!
//! The object is written out by hand: the `windows` crate's `implement` macro names the crate
//! `windows-core`, which this one does not depend on. It is a block that starts with the address
//! of its method table, as COM wants, and that counts its references; the last `Release` frees it.
//!
//! Every method that reads its arguments runs inside the boundary guard: a panic logs
//! `panic=dwrite_text` and answers `E_FAIL`. The methods give out addresses into the object's two
//! lists, which live as long as it does and never change; DirectWrite holds the object while it
//! reads them.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;
use windows::Win32::Foundation::{E_FAIL, E_NOINTERFACE, E_POINTER, S_OK};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_READING_DIRECTION, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT, IDWriteTextAnalysisSource,
    IDWriteTextAnalysisSource_Vtbl,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

/// The entry name of a panic in a method: `panic=dwrite_text`.
const TEXT_ENTRY: &str = "dwrite_text";

/// The object's methods, in the order of the interface.
static METHODS: IDWriteTextAnalysisSource_Vtbl = IDWriteTextAnalysisSource_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: query_interface,
        AddRef: add_ref,
        Release: release,
    },
    GetTextAtPosition: text_at_position,
    GetTextBeforePosition: text_before_position,
    GetParagraphReadingDirection: reading_direction,
    GetLocaleName: locale_name,
    GetNumberSubstitution: number_substitution,
};

#[repr(C)]
struct ProbeText {
    /// First: the object's address is the address of this one.
    methods: &'static IDWriteTextAnalysisSource_Vtbl,
    references: AtomicU32,
    text: Vec<u16>,
    /// With its NUL.
    language: Vec<u16>,
    errors: Log,
}

/// `sample` in a text of `language`, for DirectWrite to read. A panic's line goes to `errors`.
pub(super) fn probe_text(sample: &str, language: &str, errors: &Log) -> IDWriteTextAnalysisSource {
    let object = Box::new(ProbeText {
        methods: &METHODS,
        references: AtomicU32::new(1),
        text: sample.encode_utf16().collect(),
        language: language.encode_utf16().chain([0]).collect(),
        errors: errors.clone(),
    });
    // SAFETY: the block starts with the address of the interface's method table, and the one
    // reference it counts goes to the value made here, whose drop calls `release`.
    unsafe { IDWriteTextAnalysisSource::from_raw(Box::into_raw(object).cast()) }
}

impl ProbeText {
    /// The units from `position` to the text's end; empty past it.
    fn text_from(&self, position: u32) -> &[u16] {
        let position = usize::try_from(position).unwrap_or(usize::MAX);
        self.text.get(position..).unwrap_or_default()
    }

    /// The units before `position`; all of them past the end.
    fn text_before(&self, position: u32) -> &[u16] {
        &self.text[..self.text.len() - self.text_from(position).len()]
    }

    /// Runs a method's body inside the boundary guard.
    fn guarded(&self, body: impl FnOnce() -> HRESULT) -> HRESULT {
        guard_callback(&*self.errors, TEXT_ENTRY, E_FAIL, body)
    }
}

/// The object a method was called on.
///
/// # Safety
/// `this` is an address [`probe_text`] made, of an object that is held through `'a`: what COM asks
/// of whoever calls a method.
unsafe fn object<'a>(this: *mut c_void) -> &'a ProbeText {
    // SAFETY: the caller's duty. Nothing writes the object but its count, which is atomic.
    unsafe { &*this.cast::<ProbeText>() }
}

/// Writes the address and the length of `text` where DirectWrite wants them, a null address for an
/// empty one; `E_POINTER` when it names no place for them.
///
/// # Safety
/// `address` and `len` are null or may be written.
unsafe fn give(text: &[u16], address: *mut *mut u16, len: *mut u32) -> HRESULT {
    if address.is_null() || len.is_null() {
        return E_POINTER;
    }
    let start = if text.is_empty() {
        ptr::null_mut()
    } else {
        text.as_ptr().cast_mut()
    };
    // SAFETY: neither is null, so both may be written (the caller's duty). The address is of text
    // that DirectWrite only reads: the binding leaves out the `const` of `WCHAR const**`.
    unsafe {
        address.write(start);
        len.write(u32::try_from(text.len()).unwrap_or(0));
    }
    S_OK
}

/// # Safety
/// COM's: `this` is a held object, `iid` may be read and `found` written.
unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let source = unsafe { object(this) };
    source.guarded(|| {
        if iid.is_null() || found.is_null() {
            return E_POINTER;
        }
        // SAFETY: neither is null, so the one may be read and the other written (the caller's
        // duty). The interface given out is this object's only one, with a reference of its own.
        unsafe {
            if ![IDWriteTextAnalysisSource::IID, IUnknown::IID].contains(&*iid) {
                found.write(ptr::null_mut());
                return E_NOINTERFACE;
            }
            add_ref(this);
            found.write(this);
        }
        S_OK
    })
}

/// # Safety
/// COM's: `this` is a held object.
unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty. Nothing here panics, so there is no guard.
    let references = unsafe { &object(this).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// COM's: `this` is a held object, and the caller gives up one reference.
unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty. Nothing here panics: the object drops two lists and a count.
    let left = unsafe { &object(this).references }.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        // Every other holder's use of the object is over before it is freed.
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, so nobody uses the block again, which
        // `probe_text` made with `Box::into_raw`.
        drop(unsafe { Box::from_raw(this.cast::<ProbeText>()) });
    }
    left
}

/// # Safety
/// COM's: `this` is a held object, and the two addresses may be written.
unsafe extern "system" fn text_at_position(
    this: *mut c_void,
    position: u32,
    text: *mut *mut u16,
    len: *mut u32,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let source = unsafe { object(this) };
    // SAFETY: the caller's duty is `give`'s.
    source.guarded(|| unsafe { give(source.text_from(position), text, len) })
}

/// # Safety
/// As [`text_at_position`]'s.
unsafe extern "system" fn text_before_position(
    this: *mut c_void,
    position: u32,
    text: *mut *mut u16,
    len: *mut u32,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let source = unsafe { object(this) };
    // SAFETY: the caller's duty is `give`'s.
    source.guarded(|| unsafe { give(source.text_before(position), text, len) })
}

/// Left to right: the fallback looks at each character's own direction.
extern "system" fn reading_direction(_this: *mut c_void) -> DWRITE_READING_DIRECTION {
    DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
}

/// # Safety
/// As [`text_at_position`]'s.
unsafe extern "system" fn locale_name(
    this: *mut c_void,
    position: u32,
    len: *mut u32,
    language: *mut *mut u16,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let source = unsafe { object(this) };
    source.guarded(|| {
        // SAFETY: the caller's duty is `give`'s. The name ends at its NUL.
        let given = unsafe { give(&source.language, language, len) };
        if given == S_OK {
            // What DirectWrite wants is how much of the text the name is for: the rest of it.
            let rest = u32::try_from(source.text_from(position).len()).unwrap_or(0);
            // SAFETY: `give` wrote there.
            unsafe { len.write(rest) };
        }
        given
    })
}

/// No substitution, for the rest of the text: the probes have no digits to substitute. A null
/// object is DirectWrite's answer for none.
///
/// # Safety
/// As [`text_at_position`]'s.
unsafe extern "system" fn number_substitution(
    this: *mut c_void,
    position: u32,
    len: *mut u32,
    substitution: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let source = unsafe { object(this) };
    source.guarded(|| {
        if len.is_null() || substitution.is_null() {
            return E_POINTER;
        }
        let rest = u32::try_from(source.text_from(position).len()).unwrap_or(0);
        // SAFETY: neither is null, so both may be written (the caller's duty).
        unsafe {
            substitution.write(ptr::null_mut());
            len.write(rest);
        }
        S_OK
    })
}
