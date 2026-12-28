//! The COM object that DirectWrite reads a text from (`IDWriteTextAnalysisSource`).
//!
//! Written by hand, because the `implement` macro of the `windows` crate needs a direct dependency
//! on `windows-core`. The object starts with the address of its method table and counts its
//! references. The last `Release` frees it.
//!
//! A panic must not unwind into DirectWrite, so the methods run inside `guard_callback` and answer
//! `E_FAIL`. The addresses they give out point into lists that never change and live as long as the
//! object.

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

const TEXT_ENTRY: &str = "dwrite_text";

/// In the order of the interface.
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
    /// Has to be first: COM reads the method table's address from the start of the object.
    methods: &'static IDWriteTextAnalysisSource_Vtbl,
    references: AtomicU32,
    text: Vec<u16>,
    /// With its NUL.
    language: Vec<u16>,
    errors: Log,
}

/// `sample` in a text of `language`.
pub(super) fn probe_text(sample: &str, language: &str, errors: &Log) -> IDWriteTextAnalysisSource {
    let object = Box::new(ProbeText {
        methods: &METHODS,
        references: AtomicU32::new(1),
        text: sample.encode_utf16().collect(),
        language: language.encode_utf16().chain([0]).collect(),
        errors: errors.clone(),
    });
    // SAFETY: the block starts with the address of the interface's method table. Its one reference
    // goes to the value made here, whose drop calls `release`.
    unsafe { IDWriteTextAnalysisSource::from_raw(Box::into_raw(object).cast()) }
}

impl ProbeText {
    /// Empty when `position` is past the end.
    fn text_from(&self, position: u32) -> &[u16] {
        let position = usize::try_from(position).unwrap_or(usize::MAX);
        self.text.get(position..).unwrap_or_default()
    }

    /// The whole text when `position` is past the end.
    fn text_before(&self, position: u32) -> &[u16] {
        &self.text[..self.text.len() - self.text_from(position).len()]
    }

    fn guarded(&self, body: impl FnOnce() -> HRESULT) -> HRESULT {
        guard_callback(&*self.errors, TEXT_ENTRY, E_FAIL, body)
    }
}

/// # Safety
/// `this` was made by [`probe_text`] and is held for `'a`, as COM asks of a caller.
unsafe fn object<'a>(this: *mut c_void) -> &'a ProbeText {
    // SAFETY: the caller upholds the contract. Only the reference count changes, and it is atomic.
    unsafe { &*this.cast::<ProbeText>() }
}

/// Writes the address and length of `text`, with a null address for an empty one.
///
/// # Safety
/// `address` and `len` are null or valid for writes.
unsafe fn give(text: &[u16], address: *mut *mut u16, len: *mut u32) -> HRESULT {
    if address.is_null() || len.is_null() {
        return E_POINTER;
    }
    let start = if text.is_empty() {
        ptr::null_mut()
    } else {
        text.as_ptr().cast_mut()
    };
    // SAFETY: neither is null, so both are valid for writes. DirectWrite only reads the text: the
    // binding leaves out the `const` of `WCHAR const**`.
    unsafe {
        address.write(start);
        len.write(u32::try_from(text.len()).unwrap_or(0));
    }
    S_OK
}

/// # Safety
/// `this` is a held object. `iid` is null or valid for reads, and `found` null or valid for writes.
unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let source = unsafe { object(this) };
    source.guarded(|| {
        if iid.is_null() || found.is_null() {
            return E_POINTER;
        }
        // SAFETY: neither is null, so `iid` is valid for reads and `found` for writes. The
        // interface given out is this object's only one, with a reference of its own.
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
/// `this` is a held object.
unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract. Nothing here panics, so there is no guard.
    let references = unsafe { &object(this).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// `this` is a held object, and the caller gives up one reference.
unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract. Nothing here panics, so there is no guard: one
    // release too many wraps.
    let left = unsafe { &object(this).references }
        .fetch_sub(1, Ordering::Release)
        .wrapping_sub(1);
    if left == 0 {
        // Orders every other holder's use of the object before the free.
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, and `probe_text` made the block with
        // `Box::into_raw`.
        drop(unsafe { Box::from_raw(this.cast::<ProbeText>()) });
    }
    left
}

/// # Safety
/// `this` is a held object. `text` and `len` are null or valid for writes.
unsafe extern "system" fn text_at_position(
    this: *mut c_void,
    position: u32,
    text: *mut *mut u16,
    len: *mut u32,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let source = unsafe { object(this) };
    // SAFETY: `give` asks the same of `text` and `len` as this method.
    source.guarded(|| unsafe { give(source.text_from(position), text, len) })
}

/// # Safety
/// As for [`text_at_position`].
unsafe extern "system" fn text_before_position(
    this: *mut c_void,
    position: u32,
    text: *mut *mut u16,
    len: *mut u32,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let source = unsafe { object(this) };
    // SAFETY: `give` asks the same of `text` and `len` as this method.
    source.guarded(|| unsafe { give(source.text_before(position), text, len) })
}

/// The fallback looks at each character's own direction.
extern "system" fn reading_direction(_this: *mut c_void) -> DWRITE_READING_DIRECTION {
    DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
}

/// # Safety
/// As for [`text_at_position`].
unsafe extern "system" fn locale_name(
    this: *mut c_void,
    position: u32,
    len: *mut u32,
    language: *mut *mut u16,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let source = unsafe { object(this) };
    source.guarded(|| {
        // SAFETY: `give` asks the same of `language` and `len` as this method.
        let given = unsafe { give(&source.language, language, len) };
        if given == S_OK {
            // `len` is how much of the text the language holds for: all that is left. The name
            // itself ends at its NUL.
            let rest = u32::try_from(source.text_from(position).len()).unwrap_or(0);
            // SAFETY: `give` checked `len` and wrote to it.
            unsafe { len.write(rest) };
        }
        given
    })
}

/// No substitution, which is a null object: the probes have no digits.
///
/// # Safety
/// As for [`text_at_position`].
unsafe extern "system" fn number_substitution(
    this: *mut c_void,
    position: u32,
    len: *mut u32,
    substitution: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let source = unsafe { object(this) };
    source.guarded(|| {
        if len.is_null() || substitution.is_null() {
            return E_POINTER;
        }
        let rest = u32::try_from(source.text_from(position).len()).unwrap_or(0);
        // SAFETY: neither is null, so both are valid for writes.
        unsafe {
            substitution.write(ptr::null_mut());
            len.write(rest);
        }
        S_OK
    })
}
