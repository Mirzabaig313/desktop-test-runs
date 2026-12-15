//! Content that wipes its texts when it drops or is replaced: `zeroize` clears the whole
//! allocation of each text, spare capacity included.

use std::ops::{Deref, DerefMut};

use zeroize::Zeroize;

use crate::LiveContent;

/// A value that can wipe what it holds.
pub(crate) trait Wipe {
    fn wipe(&mut self);
}

/// Wipes the owned texts. The public title is a `&'static str` compiled into the app, so it holds
/// no data of the app's run.
impl Wipe for LiveContent {
    fn wipe(&mut self) {
        self.title.zeroize();
        self.text.zeroize();
        self.chip_text.zeroize();
    }
}

/// Wipes its value when it drops or is replaced.
pub(crate) struct Wiped<T: Wipe>(T);

impl<T: Wipe> Wiped<T> {
    pub(crate) fn new(value: T) -> Wiped<T> {
        Wiped(value)
    }
}

impl<T: Wipe> Deref for Wiped<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Wipe> DerefMut for Wiped<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Wipe> Drop for Wiped<T> {
    fn drop(&mut self) {
        self.0.wipe();
    }
}
