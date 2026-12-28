//! The system's keychain: the queries of [`items`](crate::items) as dictionaries, and the four
//! calls. Each blocks until the keychain's process has answered.
//!
//! On macOS Apple says to make the calls from any thread but one at a time ("Working with
//! Concurrency" in Security's documentation), and an `unlock` can run beside another call. So one
//! lock of the process holds each call, on every system. No other lock is taken under it.
//!
//! A secret goes in as an `NSData` over a copy that wipes itself when the last reference to that
//! `NSData` goes. What comes out is the system's own `NSData`: it is copied once into a buffer that
//! wipes itself, and its own bytes are freed unwiped.

mod bindings;

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::{Mutex, PoisonError};

use block2::RcBlock;
use framebind_plugin_secure_store::Secret;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{AnyThread, Message};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSNumber, NSString, NSUInteger};
use zeroize::Zeroizing;

use crate::items::{Changes, Key, Keychain, Query, Status, Value};
use bindings::Dictionary;

static CALLS: Mutex<()> = Mutex::new(());

/// Runs `call` alone, and releases the system's temporary objects after it.
fn one_at_a_time<T>(call: impl FnOnce() -> T) -> T {
    // It guards no value, so a poisoned lock is as good.
    let _turn = CALLS.lock().unwrap_or_else(PoisonError::into_inner);
    autoreleasepool(|_| call())
}

pub(crate) struct SystemKeychain;

impl Keychain for SystemKeychain {
    fn find(&self, query: &Query<'_>) -> Status {
        one_at_a_time(|| {
            let query = dictionary(query.pairs());
            // SAFETY: the dictionary lives through the call, and a null result asks for none.
            Status(unsafe { bindings::SecItemCopyMatching(&query, ptr::null_mut()) })
        })
    }

    fn read(&self, query: &Query<'_>) -> Result<Zeroizing<Vec<u8>>, Status> {
        one_at_a_time(|| {
            let data = copy_matching(query)?.downcast::<NSData>();
            let data = data.map_err(|_| Status::INTERNAL_COMPONENT)?;
            Ok(Zeroizing::new(data.to_vec()))
        })
    }

    fn count(&self, query: &Query<'_>) -> Result<usize, Status> {
        one_at_a_time(|| {
            let matches = copy_matching(query)?.downcast::<NSArray>();
            let matches = matches.map_err(|_| Status::INTERNAL_COMPONENT)?;
            Ok(matches.len())
        })
    }

    fn add(&self, item: &Query<'_>) -> Status {
        one_at_a_time(|| {
            let item = dictionary(item.pairs());
            // SAFETY: the dictionary lives through the call, and a null result asks for none.
            Status(unsafe { bindings::SecItemAdd(&item, ptr::null_mut()) })
        })
    }

    fn update(&self, query: &Query<'_>, changes: &Changes<'_>) -> Status {
        one_at_a_time(|| {
            let (query, changes) = (dictionary(query.pairs()), dictionary(changes.pairs()));
            // SAFETY: both dictionaries live through the call.
            Status(unsafe { bindings::SecItemUpdate(&query, &changes) })
        })
    }

    fn delete(&self, query: &Query<'_>) -> Status {
        one_at_a_time(|| {
            let query = dictionary(query.pairs());
            // SAFETY: the dictionary lives through the call.
            Status(unsafe { bindings::SecItemDelete(&query) })
        })
    }
}

/// A success with no object is an error.
fn copy_matching(query: &Query<'_>) -> Result<Retained<AnyObject>, Status> {
    let query = dictionary(query.pairs());
    let mut result = ptr::null_mut();
    // SAFETY: the dictionary lives through the call, and `result` is a place for one pointer.
    let status = Status(unsafe { bindings::SecItemCopyMatching(&query, &raw mut result) });
    // SAFETY: `result` is null, or an object with one reference that is the caller's
    // (`CF_RETURNS_RETAINED` in `SecItem.h`), which `Retained` takes over once.
    let found = unsafe { Retained::from_raw(result) };
    if status != Status::SUCCESS {
        return Err(status);
    }
    found.ok_or(Status::INTERNAL_COMPONENT)
}

fn dictionary(pairs: &[(Key, Value<'_>)]) -> Retained<Dictionary> {
    let keys: Vec<&NSString> = pairs.iter().map(|&(name, _)| key(name)).collect();
    let values: Vec<Retained<AnyObject>> = pairs.iter().map(|&(_, of)| value(of)).collect();
    let values: Vec<&AnyObject> = values.iter().map(|value| &**value).collect();
    NSDictionary::from_slices(&keys, &values)
}

fn key(key: Key) -> &'static NSString {
    // SAFETY: each is a constant that the framework sets when it is loaded with the program and
    // never changes.
    unsafe {
        match key {
            Key::Class => bindings::kSecClass,
            Key::Service => bindings::kSecAttrService,
            Key::Account => bindings::kSecAttrAccount,
            Key::UseDataProtectionKeychain => bindings::kSecUseDataProtectionKeychain,
            Key::Synchronizable => bindings::kSecAttrSynchronizable,
            Key::Accessible => bindings::kSecAttrAccessible,
            Key::ValueData => bindings::kSecValueData,
            Key::MatchLimit => bindings::kSecMatchLimit,
            Key::ReturnData => bindings::kSecReturnData,
            Key::ReturnPersistentRef => bindings::kSecReturnPersistentRef,
        }
    }
}

fn value(value: Value<'_>) -> Retained<AnyObject> {
    // SAFETY: as in `key`: constants of the framework that never change.
    let constant: &NSString = unsafe {
        match value {
            Value::GenericPassword => bindings::kSecClassGenericPassword,
            Value::WhenUnlockedThisDeviceOnly => {
                bindings::kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            }
            Value::LimitOne => bindings::kSecMatchLimitOne,
            Value::LimitAll => bindings::kSecMatchLimitAll,
            Value::Text(text) => return NSString::from_str(text).into(),
            Value::Flag(flag) => return NSNumber::new_bool(flag).into(),
            Value::Secret(secret) => return wiped_data(secret).into(),
        }
    };
    constant.retain().into()
}

/// The secret's bytes, in a copy that wipes itself when the last reference to the data goes.
fn wiped_data(secret: &Secret) -> Retained<NSData> {
    let mut bytes = Zeroizing::new(secret.expose().to_vec());
    let len = bytes.len();
    let start = NonNull::from(bytes.as_mut_slice()).cast::<c_void>();
    let bytes = Cell::new(Some(bytes));
    // Drops the copy, which wipes it. If the system never ran the block, its release would.
    let wipe = RcBlock::new(move |_: NonNull<c_void>, _: NSUInteger| drop(bytes.take()));
    // SAFETY: `start` points to `len` bytes on the heap, which the block owns: they stay where they
    // are, unchanged, until the data goes. The data copies the block and runs it once, when it is
    // deallocated (`NSData.h`), on whatever thread lets go last; the buffer that the block owns is
    // `Send`.
    unsafe {
        NSData::initWithBytesNoCopy_length_deallocator(NSData::alloc(), start, len, Some(&wipe))
    }
}

#[cfg(test)]
mod tests;
