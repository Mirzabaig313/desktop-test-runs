//! The ways an entry or its texture goes.

use framebind_render::backend::{PictureUpload, SlotSet, TextureSlot, TextureUpload};

use super::{ImageCache, ImageError, State, shown};

impl ImageCache {
    pub(super) fn evict(&mut self, index: u32) {
        self.stats.evictions += 1;
        self.drop_entry(index);
    }

    /// Drops entry `index` with its job, texture and place in the queues.
    pub(super) fn drop_entry(&mut self, index: u32) {
        self.stop_job(index);
        self.release_gpu(index);
        let Some(entry) = self.entries[index as usize].take() else {
            return;
        };
        self.live -= 1;
        self.free_bytes(entry.bytes());
        self.kept_bytes -= entry.kept_bytes();
        match entry.state {
            State::Queued => self.pending.retain(|&queued| queued != index),
            State::Decoded(_) => self.uploads_due.retain(|&due| due != index),
            _ => {}
        }
        drop(entry);
    }

    /// Cancels the job of entry `index`. Its result is ignored.
    fn stop_job(&mut self, index: u32) {
        let Some(entry) = self.entries[index as usize].as_mut() else {
            return;
        };
        if let State::Decoding { cancel, .. } = &entry.state {
            cancel.cancel();
            entry.state = State::Waiting;
            self.permit.wake_all();
        }
    }

    /// Takes entry `index` off the GPU. A create that the host has not taken is removed from the
    /// queue, otherwise a release is queued. True in the second case.
    fn release_gpu(&mut self, index: u32) -> bool {
        let Some(entry) = self.entries[index as usize].as_mut() else {
            return false;
        };
        let State::OnGpu(picture) = &entry.state else {
            return false;
        };
        let (slot, bytes) = (picture.slot, picture.bytes());
        entry.state = State::Lost;
        self.free_bytes(bytes);
        self.used.remove(slot);
        let waiting = self
            .uploads
            .iter()
            .rposition(|upload| is_create_of(upload, slot));
        match waiting {
            Some(at) => {
                drop(self.uploads.remove(at));
                false
            }
            None => {
                let release = PictureUpload::Release { slot };
                self.uploads.push(TextureUpload::Picture(release));
                true
            }
        }
    }

    /// Drops the pixels of entry `index` and keeps its key and encoded bytes.
    fn lose(&mut self, index: u32) {
        let Some(entry) = self.entries[index as usize].as_mut() else {
            return;
        };
        let bytes = entry.bytes();
        if let State::Decoded(_) = entry.state {
            self.uploads_due.retain(|&due| due != index);
        }
        entry.state = State::Lost;
        self.free_bytes(bytes);
    }

    /// Drops the entries that no handle holds.
    pub(super) fn drop_unheld(&mut self) {
        for index in 0..self.entries.len() {
            let Some(entry) = self.entries[index].as_mut() else {
                continue;
            };
            entry.holders.retain(|holder| holder.strong_count() > 0);
            if entry.holders.is_empty() {
                self.drop_entry(index as u32);
            }
        }
    }

    /// Releases every picture and cancels every job, for the background and the lock. With
    /// `keep_encoded`, the shown entries that have encoded bytes stay as lost. True when the host
    /// has releases to carry out.
    pub(crate) fn release(&mut self, keep_encoded: bool) -> bool {
        let mut released = false;
        let frame = self.frame;
        for index in 0..self.entries.len() as u32 {
            let Some(entry) = self.entries[index as usize].as_ref() else {
                continue;
            };
            let keep = keep_encoded && entry.kept.is_some() && shown(entry, frame);
            self.stop_job(index);
            released |= self.release_gpu(index);
            if keep {
                self.lose(index);
                self.entry_mut(index).retried = false;
            } else {
                self.drop_entry(index);
            }
        }
        self.pending.clear();
        let mut late = std::mem::take(&mut self.spare);
        self.results.take(&mut late);
        late.clear();
        self.spare = late;
        released
    }

    /// The surface is new, so the textures of the old one are gone. The pictures decode again when
    /// drawn.
    pub(crate) fn lost(&mut self) {
        for index in 0..self.entries.len() as u32 {
            let on_gpu = self.entries[index as usize]
                .as_ref()
                .is_some_and(|entry| matches!(entry.state, State::OnGpu(_)));
            if on_gpu {
                self.lose(index);
                // The retry was used up on the old surface.
                self.entry_mut(index).retried = false;
            }
        }
        self.used = SlotSet::new();
        self.uploads.clear();
    }

    /// The renderer refused the creates of `slots`. Each picture is decoded and sent a second time,
    /// then fails with `OutOfMemory`. The renderer holds nothing for a failed slot, so none is
    /// released. A slot with a create that the host has not taken is skipped, because the report is
    /// about the slot's earlier picture.
    pub(crate) fn failed(&mut self, slots: SlotSet) {
        for slot in slots.iter() {
            if self.uploads.iter().any(|upload| is_create_of(upload, slot)) {
                continue;
            }
            let holder = self.entries.iter().position(|entry| {
                entry.as_ref().is_some_and(
                    |entry| matches!(&entry.state, State::OnGpu(picture) if picture.slot == slot),
                )
            });
            let Some(index) = holder else {
                continue;
            };
            self.used.remove(slot);
            let index = index as u32;
            let retried = self.entry_mut(index).retried;
            self.lose(index);
            let entry = self.entry_mut(index);
            if retried {
                entry.state = State::Failed(ImageError::OutOfMemory);
            } else {
                entry.retried = true;
            }
            self.failed_since_frame = true;
        }
    }

    /// Memory pressure: evicts what the last frame did not draw and drops the encoded bytes.
    pub(crate) fn trim(&mut self) {
        let frame = self.frame;
        for index in 0..self.entries.len() as u32 {
            let undrawn = self.entries[index as usize]
                .as_ref()
                .is_some_and(|entry| entry.last_drawn != frame);
            if undrawn {
                self.evict(index);
            }
        }
        self.drop_kept();
    }

    fn drop_kept(&mut self) {
        for entry in self.entries.iter_mut().flatten() {
            entry.kept = None;
        }
        self.kept_bytes = 0;
    }
}

impl Drop for ImageCache {
    /// A result sent after this is dropped on its pool thread.
    fn drop(&mut self) {
        self.results.close();
        for entry in self.entries.iter().flatten() {
            if let State::Decoding { cancel, .. } = &entry.state {
                cancel.cancel();
            }
        }
        self.permit.wake_all();
        if let Some(pool) = self.pool.get() {
            pool.close();
        }
    }
}

fn is_create_of(upload: &TextureUpload, slot: TextureSlot) -> bool {
    matches!(
        upload,
        TextureUpload::Picture(PictureUpload::Create { slot: s, .. }) if *s == slot
    )
}
